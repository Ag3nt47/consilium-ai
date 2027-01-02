import { LocalDictationStatus, useLocalDictation } from "./transcription-ui";
import { CleanupNotifications } from "./CleanupNotifications";
import { PhoneLaunch } from "./PhoneLaunch";
import { CardWriting, CardWritingView, useCardTyping } from "./typed";
import { NETRUNNER_CONTENT_START_MS, NETRUNNER_REVEAL_ACTIVE_MS, netrunnerNestedWritingDelay } from "./card-writing.mjs";
import { clock, clockShort, day, num } from "./fmt";
import { commandElementId, fencedBlocks, handledCommands, needsAdmin, pendingCommands, runsOn, shellName, shellSystem, deniedText, type Fence, type CommandState } from "./commands";
import { computerControlLabel, deniedComputerControl, handledComputerControls, isComputerControl, isLocalControlRequest, pendingComputerControls } from "./computer-control.mjs";
import { skillResult } from "./skill-result.mjs";
import { appHarnessResult } from "./harness-adapters";
import { SkillResultCard } from "./SkillResultCard";
import McpCallBox, { isMcpCall } from "./McpCallBox";
import { CommandEditDialog } from "./CommandEditDialog";
import { createQuickPromptReceiver } from "./quick-prompt.mjs";
import { CommandReplay } from "./CommandReplay";
import { PowerShellTransfer, powerShellSourceId, type PowerShellTransferItem } from "./PowerShellTransfer";
import { hiddenFromTray } from "./tray-filter.mjs";
import { manualKeys, pollCommandKeys, runTracked, type ManualRun } from "./command-runs.mjs";
import { peerCloudReviewProof, type PeerCloudReviewProof } from "./peer-review-proof.mjs";
import { rememberCardHeights } from "./card-height-memory.mjs";
import { createHoverExpand } from "./hover-expand.mjs";
import { INITIAL_PERFORMANCE, nextPerformance } from "./performance-mode.mjs";
import { SMOOTH_CHAT_FOLLOW_MS, chatAtEnd, chatGlideStep, chatMotionEnabled, chatScrollBehavior, jumpToLatestShown, scrollChatToEnd } from "./chat-motion.mjs";
import { advanceStart, earlierStart, initialStart, startForIndex } from "./transcript-window.mjs";
import { keepSame, sameProps } from "./same-content.mjs";
import { mergeConversationEvent, mergeConversationEvents, markDeleted, orderConversationEvents } from "./conversation-events.mjs";
import { attachPathBatch, attachmentFailureMessage } from "./attachment-batch.mjs";
import { resetAnnouncement, resetsAvailableLabel } from "./reset-forecast.mjs";
import { BING_MAX_INDEX, formatBingDate, stepWallpaperIndex, wallpaperDayLabel } from "./wallpaper-nav.mjs";
import { keepWallpaper, watchWallpaper } from "./wallpaper-refresh.mjs";
import { wifiColor, wifiDetail, wifiLabel } from "./wifi-strength.mjs";
import { createAgentReadyScheduler } from "./usage-ready-refresh.mjs";
import { expireReconnectStatus, shouldAnnounceReconnect } from "./reconnect-status";
import { observeSidebarFit } from "./sidebar-fit.mjs";
import { councilFocus, followCouncilFocus } from "./council-focus.mjs";
import { taskOwnership } from "./task-ownership.mjs";
import { FullScreenButton, FullScreenControls } from "./FullScreen";
import { OS, dictationHint, paletteKey, paletteKeyWords, searchKeyWords, terminalName } from "./platform";
import { Fragment, forwardRef, lazy, memo, Suspense, useCallback, useEffect, useId, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { openUrl } from "@tauri-apps/plugin-opener";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  ACCESS_LEVELS,
  api,
  FORECAST_SITE,
  CLAUDE_RESETS_SITE,
  IN_APP,
  onActivity,
  onConversationsCleared,
  onEvent,
  onHistory,
  onInboxReplayed,
  onRetracted,
  onReconnectFocus,
  onReconnectSync,
  onTurn,
  onQuickSummon,
  senderName,
  type Access,
  type AgentActivity,
  type AgentInfo,
  type Attachment,
  type CheckResult,
  type CliInstall,
  type Council,
  type ChatEvent,
  type Conversation,
  type DailyWallpaper,
  type ResetForecast,
  type ClaudeResetHistory,
  type SystemPressure,
  type WifiStatus,
  type StagedUpdate,
  type TokenUsageReport,
  type TurnState,
  type UpdateDownloadStatus, type SwitchbladeStatus,
  type UsageWindow,
  type ModelChoice,
  type LinkStatus,
  type LinkedAiSwitchState,
  type ReconnectSyncStatus,
  type OfflineUpdateStatus,
} from "./api";
import { LocalCheck } from "./LocalCheck";
import { LocalPowerButton, LocalPowerDivider, isLocalOffline, orderLocalAis } from "./localpower";
import { councilGroups, switchBladeLocalModels } from "./council-groups.mjs";
import { ArchivedLocals, useModelStorage } from "./ModelStorage";
import { RedTeamSection } from "./RedTeamSection";
import { CouncilSection } from "./CouncilSection";
import { BlueTeamContents } from "./BlueTeamContents";
import { TransferMark, type TransferState } from "./TransferMark";
import { bluePilots, blueReady } from "./blue-team.mjs";
import { HARNESS_KEY, assignPilot, pilotsFor, readHarnesses, withBuiltIns, type Harness } from "./council-harnesses";
import { HarnessIcon } from "./HarnessIcon";
import { PILOT_ACTION, PilotOptions, pilotLabel } from "./PilotPicker";
import "./council-harnesses.css";
import { LocalWorkLogSwitch } from "./LocalWorkLogSwitch";
import "./mission.css";
import { later } from "./later";
import "./side-by-side.css";
import { shiftButton } from "./night-shift.mjs";
import { missionStatus } from "./mission.mjs";
import { ApprovalInboxButton } from "./ApprovalInboxButton";
import { useMissions, useNightShift, useWaitingApprovals } from "./panel-hooks";
import { CatchUpButton, CatchUpPanel, useCatchUp } from "./CatchUp";
import { OllamaCard } from "./OllamaCard";
import { keepTabInDialog } from "./modal-focus.mjs";
import { answerTargets, badge, trayToolMatch, trayTools, type InboxReview, type WaitingItem } from "./approval-inbox.mjs";
import { GuidesSwitch, ShortHistorySwitch } from "./GuidesSwitch";
import { LiveDrafts, LiveRepliesSwitch } from "./LiveDrafts";
import { LocalShapedRepliesSwitch } from "./LocalShapedReplies";
import { LocalThinkingSwitch } from "./LocalThinking";
import "./meaning-search.css";
import { ScorecardButton } from "./ScorecardButton";
import { canListen, canSpeak, isEcho, Listener, parseVoiceCommand, RESUME_AFTER_MS, startsInterrupt, voiceOn } from "./voice";
import { onSpecialistVoice, refreshVoicePacks, VoiceDirector } from "./voice-packs";
import { VoicePackPrompt } from "./VoicePackPrompt";
import { azureSpeechRegion } from "./azure-speech";
import { AgentVoiceMeter, usePlaybackSpectrum, VoiceVisualizer } from "./visualizer";
import { FOLDER_HOVER_CLOSE_MS, FOLDER_HOVER_OPEN_MS, UpdateMenu, type Pick as ProjectPick } from "./UpdateMenu";
import { folderContains, focusPrompt, focusScope, updateAllPrompt } from "./update-menu-prompts.mjs";
import { checkForUpdate, nextUpdateCheckDelay, getUpdateRepository, setUpdateRepository, RELEASES_URL, type UpdateCheckHooks, type UpdateInfo } from "./updates";
import { UpdateEmblem, updateEmblemLabel, type UpdatePhase } from "./updateemblem";
import { updateControl } from "./update-control.mjs";
import { clearResume, mayReload, peekResume, readyToApply, saveResume } from "./auto-ui-apply.mjs";
import { addBelow, createDeliver, putBack } from "./deliver.mjs";
import { OPEN_DIALOG, UNSAVED_EDIT, mayInterrupt, type HeldWork } from "./may-interrupt.mjs";
import { installHoverTips } from "./tooltip";
import { buildFeatureRequest, FEATURE_DESCRIPTION_MAX, FEATURE_NAME_MAX, wrappedFocusIndex } from "./feature-request.mjs";
import { composerRoundCount, composerTargetIds, isFullCouncilSelection } from "./composer-routing.mjs";
import { AuditDrawer, loadPersona, PersonaChips, savePersona, withPersona } from "./qol";
import { MessagingIndicator, MessagingSettings } from "./messaging";
import { ReleaseBuildBadge } from "./ReleaseBuildBadge";
import { LinkIndicator, LinkSettings } from "./link";
import { ConversationList } from "./ConversationList";
import "./conversation-search.css";
import { ActivityFeed } from "./ActivityFeed";
import { StopButton, StoppedNote, useStopState } from "./StopButton";
import { ResearchMenu } from "./ResearchMenu";
import { MenuButtons, MenuReturn, useSideMenu } from "./SideMenu";
import "./side-menu.css";
import { messageElementId } from "./conversation-search.mjs";
import type { BackdropMode, BackdropPrefs } from "./TelemetryBackdrop";
import { MaterialCard } from "./MaterialCard";
import { CardReveal, RevealOnArrival, commandRevealOutcomes, commandRevealReceipt, createCardArrivals, nestedRevealStyle, type CardArrivals, type CommandRevealState } from "./CardReveal";
import { commandDisclosure } from "./command-disclosure.mjs";
import { ChatAttachments } from "./ChatAttachments";
import { ChatQuickHints } from "./ChatQuickHints";
import { isMaterialLanguage } from "./materials.mjs";
import { CiBadge, ProjectVersions } from "./projects";
import { useCommandProgress, useMessageProgress } from "./LiveProgress";
import { StatusBoxCard, StatusDock } from "./StatusBox";
import { isStatusLanguage } from "./status-boxes.mjs";
import { ACTION_PREFIX, CHANGE_ACTION, actionLine, isWidgetEditLanguage, isWidgetLanguage } from "./genui.mjs";
import { widgetReply } from "./widget-reply.mjs";
import { WidgetActionLine, WidgetCard, WidgetEditCard, WidgetStage, useWidgetHub } from "./WidgetCard";
import { SCENE_ACTION_PREFIX, isSceneLanguage, sceneReply } from "./scene.mjs";
import { SceneActionLine, SceneChip, useAureliaScenes } from "./SceneChip";
import { TaskBoardPanel } from "./tasks";
import { WindowBridgeContext } from "./WindowBridge";
import { aisForWindow, computerForWindow, runningForWindow, tasksForWindow, type BridgeSources } from "./window-bridge.mjs";
import { estimate as estimateProgress, liveProgress } from "./live-progress.mjs";
import { demoData } from "./demo-data";
import { DEMO_TOUR, IN_SHELL, playDemo, takeDemoReturn } from "./demo-guard.mjs";
import { WorkspaceCardOpen } from "./WorkspaceCardOpen";
import { ProjectWorkspacePanel, createProjectWorkspaceActions, useProjectWorkspace } from "./ProjectWorkspace";
import { toggleWorkspace, workspaceIsOpen } from "./workspace-state.mjs";
import { autoRunBoxPlace } from "./autorun-box.mjs";
import { activityColorGroup } from "./activity-colors.mjs";
import { getLinkedCouncilEntries, getPeerProgressEntries, getProgressEntries, mergeActivitySnapshot, observedLinkedAgents } from "./agent-progress.mjs";
import { keepWatching, preserveSettings, turnOff } from "./features/live-monitor/automation.mjs";
import { useFeatureHub } from "./features/hub";
import { FeatureDrawers, FeaturePanels, FeatureSettings, FeatureSettingsPanes, FeatureSlot } from "./features/Slots";
import { SettingsNav } from "./features/SettingsNav";
import { openConversation } from "./features/paged-chats/api";
import { addedBefore } from "./features/paged-chats/pages.mjs";
import { explainabilityRow } from "./explainability-rows.mjs";
import { extractTaskClaims, parseDirectiveLine, parseTaskLine, parseTasksNote, participantColor, tokenizeStyled } from "./chat-highlights.mjs";
import {
  EXPLAINABILITY_SETTLE_MS,
  createSlotFloorState,
  nextSlotFloor,
  observeExplainabilitySlot,
  slotMinBlockSize,
  type SlotFloorState,
} from "./explainability-layout.mjs";
// Last, so that it keeps the last word over the panels' own styles.
import "./styles.css";

const demoTour = DEMO_TOUR !== null;
const { demoAddAi = false, demoDraft = "", demoRuleBooks = false, demoSettings = false, demoTheme = null } = demoData() ?? {};
const ApprovalInbox = later(() => import("./ApprovalInbox").then((module) => module.ApprovalInbox));
const BranchesDrawer = later(() => import("./branches").then((module) => module.BranchesDrawer));
const ConversationSearch = later(() => import("./ConversationSearch").then((module) => module.ConversationSearch));
const LocalAiPreferences = later(() => import("./LocalAiPreferences").then((module) => module.LocalAiPreferences));
const MeaningSearchSettings = later(() => import("./MeaningSearch").then((module) => module.MeaningSearchSettings));
const ProcessInventoryView = later(() => import("./ProcessInventoryView").then((module) => module.ProcessInventoryView));
const UpdateRepository = later(() => import("./UpdateRepository").then((module) => module.UpdateRepository));
const CustomAiForm = later(() => import("./customai").then((module) => module.CustomAiForm));
const DemoDirector = later(() => import("./DemoDirector").then((module) => module.DemoDirector));
const MemoryInspector = later(() => import("./MemoryInspector").then((module) => module.MemoryInspector));
const MissionPanel = later(() => import("./MissionPanel").then((module) => module.MissionPanel));
const NightShiftPanel = later(() => import("./NightShift").then((module) => module.NightShiftPanel));
const RepoDrawer = later(() => import("./repo").then((module) => module.RepoDrawer));
const RuleBooks = later(() => import("./RuleBooks").then((module) => module.RuleBooks));
const ToolsSettings = later(() => import("./tools").then((module) => module.ToolsSettings));
const TrainingPacks = later(() => import("./TrainingPacks").then((module) => module.TrainingPacks));
const VoicePacksSettings = later(() => import("./VoicePacksSettings").then((module) => module.VoicePacksSettings));
const VoiceSettings = later(() => import("./voicesettings").then((module) => module.VoiceSettings));
const UpgradeProgress = lazy(() => import("./UpgradeProgress"));
const WINDOW_CONTROL = (OS === "mac" || OS === "windows") && IN_APP;
const OfflineSkills = lazy(() => import("./OfflineSkills"));
const EnvironmentAudit = lazy(() => import("./EnvironmentAudit"));
const NetworkDisplays = lazy(() => import("./NetworkDisplays"));
const AppHarness = lazy(() => import("./AppHarness"));
const CouncilHarnesses = lazy(() => import("./CouncilHarnesses"));
const McpServers = lazy(() => import("./McpServers"));
const ModulesPanel = lazy(() => import("./ModulesPanel"));
const AgentRoster = lazy(() => import("./AgentRoster"));

const THEMES = [
  { id: "glass", name: "GlassOS", note: "Translucent spatial panes, soft depth and liquid highlights" },
  { id: "retro84", name: "Retro '84", note: "Synthwave CRT, neon frames and terminal readouts" },
  { id: "netrunner", name: "Netrunner", note: "Tactical cyberdeck HUD, chamfers and dense telemetry (default)" },
] as const;

/** Official account/key and plan portals used by the approval-gated Add AI wizard. */
const PROVIDER_PORTALS: Record<string, { account: string; accountLabel: string; plan?: string }> = {
  gpt: { account: "https://chatgpt.com/", accountLabel: "Open ChatGPT", plan: "https://chatgpt.com/#pricing" },
  claude: { account: "https://claude.ai/", accountLabel: "Open Claude", plan: "https://claude.ai/upgrade" },
  gemini: {
    account: "https://antigravity.google/pricing?app=cli",
    accountLabel: "Open Antigravity plans",
    plan: "https://antigravity.google/pricing?app=cli",
  },
  grok: { account: "https://console.x.ai/", accountLabel: "Open xAI console", plan: "https://console.x.ai/" },
  deepseek: {
    account: "https://platform.deepseek.com/api_keys",
    accountLabel: "Open DeepSeek API keys",
    plan: "https://platform.deepseek.com/top_up",
  },
};

const knownTheme = (id: string | null | undefined) => THEMES.some((t) => t.id === id);
const TelemetryBackdrop = lazy(() => import("./TelemetryBackdrop"));
const BackdropSettings = lazy(() => import("./TelemetryBackdrop").then((module) => ({ default: module.BackdropSettings })));
const backdropModes = { rain: "Matrix code rain", static: "Static glass", stealth: "Stealth solid" };
const defaultBackdrop: BackdropPrefs = { enabled: false, mode: "rain", filter: "all", opacity: 22, speed: 100, fps: 30 };
const nextBackdrop = (mode: BackdropMode): BackdropMode => mode === "rain" ? "static" : mode === "static" ? "stealth" : "rain";

type Prefs = { theme: string; effects: boolean; autoUpdate: boolean; autoApplyUi: boolean; showComposerTools: boolean; bingWallpaper: boolean; dailyTokenWarning: number; backdrop: BackdropPrefs; floatingPrompt: boolean };
const PREFS_KEY = "consilium.prefs";
const REQUEST_FLOOR_KEY = "consilium.request-floor.v2";

function loadPrefs(): Prefs {
  // New installs start in Netrunner; anyone who has already picked a theme keeps it.
  const defaults: Prefs = { theme: "netrunner", effects: true, autoUpdate: true, autoApplyUi: true, showComposerTools: false, bingWallpaper: true, dailyTokenWarning: 0, backdrop: defaultBackdrop, floatingPrompt: false };
  // Demo mode (README screenshots) uses Netrunner unless ?theme= says otherwise.
  if (!IN_APP) return { ...defaults, theme: knownTheme(demoTheme) ? demoTheme! : "netrunner", autoUpdate: false };
  try {
    const stored = JSON.parse(localStorage.getItem(PREFS_KEY) || "{}");
    const saved: Prefs = { ...defaults, ...stored, backdrop: { ...defaultBackdrop, ...stored.backdrop } };
    // Themes that were removed (Consilium, Cyber, Slate, CRT) fall back to Netrunner.
    return knownTheme(saved.theme) ? saved : { ...saved, theme: defaults.theme };
  } catch {
    return defaults;
  }
}

// Where the human was before a screen update reloaded the page (read once, at load). It stays
// saved until this screen confirms it started, so a rolled-back swap still restores it.
const RESUME = IN_APP ? peekResume(sessionStorage) : null;
// Back from the demo: the conversation and unsent message that were open when it started.
const BACK = IN_APP && !RESUME ? takeDemoReturn() : null;

function savePrefs(p: Prefs) {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(p));
  } catch {
    /* not saved; the choice still applies until the app closes */
  }
}

/**
 * Ignore the historical backlog when request tracking is first introduced to an existing
 * conversation. The floor is saved per conversation; every later REQUEST remains pending across
 * reloads until an Approved, Denied, or custom Response event resolves it.
 */
function initializeRequestFloor(conversation: string, loaded: ChatEvent[]): number {
  if (!IN_APP) return 0;
  const key = `${REQUEST_FLOOR_KEY}.${conversation}`;
  try {
    const saved = Number.parseInt(localStorage.getItem(key) ?? "", 10);
    if (Number.isSafeInteger(saved) && saved >= 0) return saved;
    const floor = loaded.reduce((largest, event) => Math.max(largest, event.seq), 0);
    localStorage.setItem(key, String(floor));
    return floor;
  } catch {
    // The in-memory floor still prevents old requests from appearing during this session.
    return loaded.reduce((largest, event) => Math.max(largest, event.seq), 0);
  }
}

/** Copies text, falling back to a hidden text area where the async clipboard API is refused. */
async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    /* fall through to the older method */
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  const ok = document.execCommand("copy");
  area.remove();
  if (!ok) throw new Error("the clipboard isn't available");
}

function time(ts: number) {
  return clock(ts);
}

function ConversationTitle({ title, rename }: { title: string; rename: (title: string) => void }) {
  const [draft, setDraft] = useState<{ original: string; value: string } | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef(false);
  const editing = draft !== null;

  useEffect(() => {
    if (!editing && returnFocus.current) {
      returnFocus.current = false;
      button.current?.focus();
    }
  }, [editing]);

  return draft !== null ? (
    <input
      className="title-edit"
      autoFocus
      value={draft.value}
      maxLength={60}
      aria-label="Conversation title"
      onChange={(event) => setDraft({ ...draft, value: event.target.value })}
      onFocus={(event) => event.target.select()}
      onBlur={(event) => {
        const next = event.currentTarget.value.trim();
        setDraft(null);
        if (next && next !== draft.original.trim() && next !== title) rename(next);
      }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || (event.key !== "Enter" && event.key !== "Escape")) return;
        event.preventDefault();
        returnFocus.current = true;
        if (event.key === "Enter") event.currentTarget.blur();
        else setDraft(null);
      }}
    />
  ) : (
    <h1>
      <button type="button" className="title-rename" ref={button} onClick={() => setDraft({ original: title, value: title })}
        title="Rename this conversation" aria-label={`Rename conversation: ${title}`}>
        {title}<span className="title-pencil" aria-hidden>✎</span>
      </button>
    </h1>
  );
}

type SeenReceipt = { agent: string; ts: number };

/** Read receipts are compact log events that can cover several messages at the same timestamp. */
function receiptsByMessage(events: ChatEvent[]): Map<string, SeenReceipt[]> {
  const out = new Map<string, SeenReceipt[]>();
  for (const event of events) {
    if (event.kind !== "seen") continue;
    for (const message of event.seen ?? []) {
      const readers = out.get(message) ?? [];
      if (!readers.some((reader) => reader.agent === event.sender)) {
        readers.push({ agent: event.sender, ts: event.ts });
        out.set(message, readers);
      }
    }
  }
  return out;
}

function SeenLine({ receipts, agents }: { receipts: SeenReceipt[]; agents: AgentInfo[] }) {
  if (!receipts.length) return null;
  return (
    <div className="seen-line" aria-label={`Seen by ${receipts.length} AI${receipts.length === 1 ? "" : "s"}`}>
      <em>Seen:</em>{" "}
      {receipts
        .slice()
        .sort((a, b) => a.ts - b.ts)
        .map((receipt) => `${senderName(receipt.agent, agents)} ${time(receipt.ts)}`)
        .join(" · ")}
    </div>
  );
}

function taskColor(agent: string): string {
  return participantColor(agent);
}

function ClaimedTask({ event, agents }: { event: ChatEvent; agents: AgentInfo[] }) {
  const claims = useMemo(() => extractTaskClaims(event.text, event.sender, agents), [event.text, event.sender, agents]);
  if (!claims.length) return null;
  return (
    <div className="task-claims-container">
      {claims.map((c, idx) => (
        <div key={idx} className="task-claim-italic" style={{ color: taskColor(c.agent) }}>
          <span className="task-dot" style={{ backgroundColor: taskColor(c.agent) }} />
          <em>
            ↳ <b>{senderName(c.agent, agents)}</b> {c.action}: {c.task} <small className="task-ts">({time(event.ts)})</small>
          </em>
        </div>
      ))}
    </div>
  );
}

function taskObjective(text: string): string {
  const first = text
    .split("\n")
    .map((line) => line.trim())
    .find((line) => line && !/^\[(?:Persona|Role):/i.test(line));
  if (!first) return "this request";
  return first.length > 90 ? `${first.slice(0, 87)}…` : first;
}

/**
 * Ownership is distinct from explainability: this says who took the input and why, while live
 * Reading/Editing/Running telemetry remains exclusively in the activity line at the bottom.
 */
function TaskOwnership({ ids, queued = [], objective, agents }: { ids: string[]; queued?: string[]; objective: string; agents: AgentInfo[] }) {
  if (!ids.length && !queued.length) return null;
  return (
    <div className="active-tasks task-ownership" aria-label="AIs working on this message">
      {ids.map((id) => (
        <div key={id} className="task-pill" style={{ borderColor: taskColor(id) }} title={`${senderName(id, agents)} is working on: ${objective}`}>
          <span className="task-dot" style={{ backgroundColor: taskColor(id) }} />
          <b>{senderName(id, agents)}</b>
          <span>is working on</span>
          <small>{objective}</small>
        </div>
      ))}
      {queued.map((id) => (
        <div key={`queued-${id}`} className="task-pill task-pill-queued" style={{ borderColor: taskColor(id) }} title={`${senderName(id, agents)} is still answering an earlier message and takes this one next: ${objective}`}>
          <span className="task-dot" style={{ backgroundColor: taskColor(id) }} />
          <b>{senderName(id, agents)}</b>
          <span>takes this next</span>
          <small>{objective}</small>
        </div>
      ))}
    </div>
  );
}

function formatTokens(n: number): string {
  if (n >= 1_000_000) return (n / 1_000_000).toFixed(1).replace(/\.0$/, "") + "M";
  if (n >= 1_000) return (n / 1_000).toFixed(1).replace(/\.0$/, "") + "k";
  return num(n);
}

/** A line of text with `inline code` spans, **bold** and @participant mentions rendered cleanly. */
type InlineProgress = { visible: number; cursor: boolean };

function Inline({ text, agents = [], writingDelay, progress }: { text: string; agents?: readonly AgentInfo[]; writingDelay?: number; progress?: InlineProgress }) {
  const tokens = tokenizeStyled(text, agents);
  if (writingDelay !== undefined && tokens.length === 1 && tokens[0].type === "text" && !tokens[0].bold) {
    return <CardWriting text={tokens[0].text} enabled delay={writingDelay} />;
  }
  const render = (length: number) => {
    const drawn = tokens.map((tok, i) => {
        const codeMark = tok.type === "code" ? 1 : 0;
        const shown = tok.text.slice(0, Math.max(0, length - tok.at - codeMark));
        if (!shown) return null;
        if (tok.type === "code") return <code key={i}>{shown}</code>;
        if (tok.type === "mention") {
          return (
            <span
              key={i}
              className={`mention mention-${tok.id}`}
              style={{ "--mention-color": tok.color } as CSSProperties}
              title={tok.computer ? `${tok.id} on ${tok.computer}` : undefined}
            >
              {shown}
            </span>
          );
        }
        return shown;
    });
    return drawn.map((part, i) => part !== null && tokens[i].bold ? <strong key={i}>{part}</strong> : part);
  };
  if (progress && (progress.visible < text.length || progress.cursor)) {
    return <CardWritingView full={render(text.length)} visible={render(progress.visible)} cursor={progress.cursor} />;
  }
  return render(text.length);
}

/** The human's answer to a request, as sent by the Approve and Deny buttons. */
/** Requests and command boxes waiting longer than this leave the request tray (they stay in the chat). */
const STALE_AFTER_MS = 24 * 60 * 60 * 1000;

function decisionText(request: string, approved: boolean): string {
  return `${approved ? "Approved" : "Denied"}: ${request.trim()}`;
}

/** A free-form answer from the response field in a REQUEST card. */
function responseText(request: string, response: string): string {
  return `Response to request: ${request.trim()}\n${response.trim()}`;
}

function requestKey(eventId: string, line: number): string {
  return `${eventId}:${line}`;
}

function requestResponseTargets(
  events: ChatEvent[], key: string, requester: string, memberIds: readonly string[],
  selected: { to: string[]; useLocalFallback: boolean },
): { to: string[]; useLocalFallback: boolean } {
  const eventId = key.slice(0, key.lastIndexOf(":"));
  const linked = events.some((event) => event.id === eventId && !!event.via);
  const direct = !linked && memberIds.includes(requester);
  const to = direct ? [requester] : selected.to;
  return { to, useLocalFallback: !direct && (selected.useLocalFallback || (linked && to.length === 0)) };
}

/**
 * Match each human button answer to the request cards that existed when it was sent.
 * Keeping event-specific keys means a later request with the same wording still gets fresh buttons.
 */
type RequestResolution = "approved" | "denied" | "responded" | "withdrawn";

/** A request's wording, for matching a WITHDRAW line to it: case, spacing and end punctuation aside. */
function requestWords(text: string): string {
  return text.toLowerCase().replace(/\s+/g, " ").trim().replace(/[.?!:;,]+$/, "");
}

/** Whether `withdrawal` (the text after WITHDRAW:) names `request`: the same words, or the start of them. */
function withdraws(withdrawal: string, request: string): boolean {
  const [w, r] = [requestWords(withdrawal), requestWords(request)];
  if (w === "all" || w === "all requests" || w === r) return true;
  return w.length >= 12 && (r.startsWith(w) || w.startsWith(r));
}

function requiresHumanApproval(request: string): boolean {
  return /^\s*\[HUMAN_ONLY\](?:\s|$)/i.test(request)
    || /(?:INSTALL_COMMAND_JSON|ELEVATED_COMMAND_JSON):/i.test(request);
}

function requestText(line: string): string | null {
  return /^\s*REQUEST:\s*(\S.*)$/i.exec(line)?.[1].trim() ?? null;
}

/** One line of a message that the request scans act on: a REQUEST or a WITHDRAW, and which line it is. */
type RequestLine = { line: number; request: string; withdrawal?: undefined } | { line: number; withdrawal: string; request?: undefined };

/**
 * The REQUEST and WITHDRAW lines of one message, read once. Three scans below run for every event
 * that arrives, and each cut every message of the conversation into lines again: about 70 ms an
 * event at 5,000 long messages. A message's text is not changed after it is written, so its lines
 * are kept beside it for as long as the message itself is, and the text is compared in case one
 * ever is. The table hangs on this function, not beside it, because
 * tests/request-tray-replay.test.mjs lifts these functions out of the file by name.
 */
function requestLines(event: ChatEvent): readonly RequestLine[] {
  const self = requestLines as typeof requestLines & { kept?: WeakMap<ChatEvent, { text: string; lines: readonly RequestLine[] }> };
  const kept = (self.kept ??= new WeakMap());
  const known = kept.get(event);
  if (known && known.text === event.text) return known.lines;
  const lines: RequestLine[] = [];
  for (const [line, text] of event.text.split(/\r?\n/).entries()) {
    const withdrawal = /^\s*WITHDRAW:\s*(.+)$/i.exec(text)?.[1].trim();
    if (withdrawal) {
      lines.push({ line, withdrawal });
      continue;
    }
    const request = requestText(text);
    if (request) lines.push({ line, request });
  }
  kept.set(event, { text: event.text, lines });
  return lines;
}

/**
 * Stable identity of the ordinary local requests that should wake an already-enabled Auto-run
 * chat. Depending on the request keys, rather than only whether one exists, also wakes when one
 * request is resolved and another appears in the same event snapshot.
 */
function localAutoApprovalSignature(
  events: ChatEvent[],
  unanswered: readonly string[],
  autoApproves: boolean,
  off: readonly string[] = [],
  memberIds?: readonly string[],
): string {
  if (!autoApproves || !unanswered.length) return "";
  const pending = new Set(unanswered);
  const keys: string[] = [];
  const freshAfter = Date.now() - STALE_AFTER_MS;
  for (const event of events) {
    // A linked computer approves its own AI requests. Rechecking those here would create two
    // competing approval receipts when Auto-run is enabled at both ends. The backend also skips
    // AIs switched off in this chat, so asking for them would only keep a recheck loop alive.
    if (event.sender === "human" || event.via || off.includes(event.sender)) continue;
    if (event.ts < freshAfter || event.source_event) continue;
    if (memberIds && !memberIds.includes(event.sender)) continue;
    let requestIndex = 0;
    for (const { line: index, request } of requestLines(event)) {
      if (!request) continue;
      const structured = event.requests?.[requestIndex++] === request;
      const key = requestKey(event.id, index);
      if (structured && pending.has(key) && !requiresHumanApproval(request)) keys.push(key);
    }
  }
  return keys.join("\n");
}

function answeredRequests(events: ChatEvent[]): Map<string, RequestResolution> {
  const out = new Map<string, RequestResolution>();
  const waiting = new Map<string, string[]>();
  const waitingByRef = new Map<string, { key: string; request: string; sender: string }>();
  const waitingBySource = new Map<string, { key: string; request: string; sender: string }>();
  const peerApprovals = new Set<string>();
  const peerReviewOutcomes = new Map<string, PeerCloudReviewProof>();
  // Who asked each waiting request (sender and computer), so an AI only withdraws its own.
  const asker = new Map<string, string>();
  // Display order breaks equal timestamps by source ID. Replay local decisions in journal
  // order so an earlier denial or withdrawal wins even if an approval was displayed first.
  if (events.some((event, index) => index > 0 && event.seq < events[index - 1].seq)
      && events.some((event) => event.sender === "consilium" && !event.via
        && event.text.startsWith("Auto-continue: auto-approved") && event.text.includes("Auto-approval request refs: "))) {
    events = events.slice().sort((a, b) => a.seq - b.seq);
  }
  // Exact local receipts can arrive before their referenced requests.
  const localApprovals = new Map<string, ChatEvent[]>();
  const resolveLocalApproval = (refKey: string) => {
    const entry = waitingByRef.get(refKey);
    const receipts = localApprovals.get(refKey);
    if (!entry || !receipts) return;
    localApprovals.delete(refKey);
    if (out.has(entry.key) || requiresHumanApproval(entry.request)) return;
    if (!receipts.some((receipt) =>
      receipt.to.includes(entry.sender))) return;
    const keys = waiting.get(entry.request);
    const position = keys?.indexOf(entry.key) ?? -1;
    if (!keys || position < 0) return;
    keys.splice(position, 1);
    if (!keys.length) waiting.delete(entry.request);
    out.set(entry.key, "approved");
  };
  const resolvePeerApproval = (sourceKey: string) => {
    const entry = waitingBySource.get(sourceKey);
    if (!entry || requiresHumanApproval(entry.request) || out.has(entry.key)) return;
    const review = peerReviewOutcomes.get(sourceKey);
    const reviewed = review?.quote === entry.request && review.item.sender === entry.sender;
    if (!reviewed && !peerApprovals.has(sourceKey)) return;
    const keys = waiting.get(entry.request);
    const position = keys?.indexOf(entry.key) ?? -1;
    if (!keys || position < 0) return;
    keys.splice(position, 1);
    if (!keys.length) waiting.delete(entry.request);
    out.set(entry.key, reviewed && review?.action === "deny" ? "denied" : "approved");
  };
  for (const e of events) {
    // Only the authenticated, typed peer receipt imported by native sync can resolve linked
    // requests. Canonical source IDs survive mirror-local journal IDs and out-of-order replay.
    if (e.sender === "consilium" && e.kind === "system" && e.via) {
      const review = peerCloudReviewProof(e);
      if (review?.item.kind === "request") {
        const key = requestKey(review.item.event_id, review.item.index);
        peerReviewOutcomes.set(key, review);
        resolvePeerApproval(key);
        continue;
      }
      const origin = /^ev:([^/]+)\/[^/]+$/.exec(e.source_event ?? "")?.[1];
      const prefix = "Peer auto-approval request refs: ";
      const line = e.text.split(/\r?\n/).find((value) => value.startsWith(prefix));
      if (!origin || !line) continue;
      let refs: unknown;
      try { refs = JSON.parse(line.slice(prefix.length)); } catch { continue; }
      if (!Array.isArray(refs)) continue;
      for (const ref of refs) {
        if (!Array.isArray(ref) || ref.length !== 2) continue;
        const [source, index] = ref;
        if (typeof source !== "string" || /^ev:([^/]+)\/[^/]+$/.exec(source)?.[1] !== origin || !Number.isSafeInteger(index) || index < 0) continue;
        const key = requestKey(source, index);
        peerApprovals.add(key);
        resolvePeerApproval(key);
      }
      continue;
    }
    if (e.sender === "consilium" && e.kind === "system" && !e.via && e.text.startsWith("Cloud review outcome: ")) {
      try {
        const receipt = JSON.parse(e.text.split(/\r?\n/, 1)[0].slice("Cloud review outcome: ".length));
        const item = receipt?.item;
        if (receipt?.completed === true && item?.kind === "request" && typeof item.event_id === "string"
            && Number.isSafeInteger(item.index) && item.index >= 0 && ["approve", "deny"].includes(receipt.action)) {
          const entry = waitingByRef.get(requestKey(item.event_id, item.index));
          const keys = entry && waiting.get(entry.request);
          const position = entry && keys ? keys.indexOf(entry.key) : -1;
          if (entry && keys && position >= 0 && entry.sender === item.sender && !requiresHumanApproval(entry.request)) {
            keys.splice(position, 1);
            if (!keys.length) waiting.delete(entry.request);
            out.set(entry.key, receipt.action === "approve" ? "approved" : "denied");
          }
        }
      } catch { /* A malformed system receipt leaves the card pending. */ }
      continue;
    }
    // In an auto-run chat, Consilium approves waiting requests on the human's behalf, one
    // "Approved: <request>" line each in an auto-continue note (src-tauri/src/autocontinue.rs).
    // Explicit human-only, install, and elevation requests still require a real human approval.
    if (e.sender === "consilium" && !e.via && e.text.startsWith("Auto-continue")) {
      const prefix = "Auto-approval request refs: ";
      const receiptLines = e.text.split(/\r?\n/);
      // Both exact and legacy receipts must be local and addressed.
      if (e.kind !== "system" || e.source_event != null || e.via != null
          || !Array.isArray(e.to) || e.to.length === 0
          || !/^Auto-continue: auto-approved(?: because Auto-run this chat is on)?:$/.test(receiptLines[0])) continue;
      // A damaged reference marker must never fall back to text matching.
      const markers = receiptLines.filter((line) =>
        /^\s*Auto(?:-|\s+)approval\b/i.test(line));
      if (markers.length > 0) {
        if (markers.length !== 1 || !markers[0].startsWith(prefix)) continue;
        let refs: unknown;
        try {
          refs = JSON.parse(markers[0].slice(prefix.length));
        } catch {
          continue;
        }
        // Validate every reference before resolving any request.
        if (!Array.isArray(refs) || refs.length === 0 || !refs.every((ref) =>
          Array.isArray(ref) && ref.length === 2
          && typeof ref[0] === "string" && ref[0].trim().length > 0
          && Number.isSafeInteger(ref[1]) && ref[1] >= 0)) continue;
        for (const ref of refs) {
          const [eventId, index] = ref;
          const refKey = requestKey(eventId, index);
          const receipts = localApprovals.get(refKey) ?? [];
          receipts.push(e);
          localApprovals.set(refKey, receipts);
          resolveLocalApproval(refKey);
        }
        continue;
      }
      for (const line of e.text.split(/\r?\n/)) {
        const request = /^Approved:\s*(.+)$/.exec(line.trim())?.[1].trim();
        if (!request || requiresHumanApproval(request)) continue;
        const keys = waiting.get(request);
        const position = keys?.findIndex((key) => {
          const owner = asker.get(key);
          return owner?.endsWith("|") && e.to.includes(owner.slice(0, -1));
        }) ?? -1;
        if (!keys || position < 0) continue;
        const [key] = keys.splice(position, 1);
        out.set(key, "approved");
        if (!waiting.get(request)?.length) waiting.delete(request);
      }
      continue;
    }
    if (e.kind !== "message" && e.kind !== "error") continue;
    if (e.sender !== "human") {
      const me = `${e.sender}|${e.via ?? ""}`;
      let requestIndex = 0;
      for (const { line, request, withdrawal } of requestLines(e)) {
        if (withdrawal) {
          for (const [request, keys] of [...waiting]) {
            if (!withdraws(withdrawal, request)) continue;
            const left = keys.filter((k) => {
              if (asker.get(k) !== me) return true;
              out.set(k, "withdrawn");
              return false;
            });
            if (left.length) waiting.set(request, left);
            else waiting.delete(request);
          }
          continue;
        }
        if (!request) continue;
        const key = requestKey(e.id, line);
        const entry = { key, request, sender: e.sender };
        // A local auto-approval ref can never settle a same-worded request from another device.
        const localKey = e.via || e.source_event ? null : requestKey(e.id, requestIndex);
        const sourceKey = e.via && e.source_event ? requestKey(e.source_event, requestIndex) : null;
        requestIndex++;
        asker.set(key, me);
        waiting.set(request, [...(waiting.get(request) ?? []), key]);
        if (localKey !== null) {
          waitingByRef.set(localKey, entry);
          resolveLocalApproval(localKey);
        }
        if (sourceKey) {
          waitingBySource.set(sourceKey, entry);
          if (peerApprovals.has(sourceKey) || peerReviewOutcomes.has(sourceKey)) resolvePeerApproval(sourceKey);
        }
      }
      continue;
    }
    if (e.kind !== "message") continue;
    const answer = /^(Approved|Denied|Response to request):\s*([^\n]+)(?:\n[\s\S]*)?$/i.exec(e.text.trim());
    if (!answer) continue;
    const request = answer[2].trim();
    const queued = waiting.get(request);
    const key = queued?.shift();
    if (key) {
      const kind = answer[1].toLowerCase();
      out.set(key, kind === "approved" ? "approved" : kind === "denied" ? "denied" : "responded");
      if (!queued?.length) waiting.delete(request);
    }
  }
  return out;
}

/** Requests from the AIs that haven't been approved or denied yet, oldest first. */
function pendingRequests(events: ChatEvent[], answered: Map<string, RequestResolution>, afterSeq: number | null): string[] {
  if (afterSeq === null) return [];
  const freshAfter = Date.now() - STALE_AFTER_MS;
  const out: string[] = [];
  for (const e of events) {
    if ((e.seq <= afterSeq && e.ts < freshAfter) || (e.kind !== "message" && e.kind !== "error") || e.sender === "human") continue;
    let requestIndex = 0;
    for (const { line, request } of requestLines(e)) {
      if (!request) continue;
      const structured = e.requests?.[requestIndex++] === request;
      // The historical migration floor must not discard a fresh structured request on a
      // reconnect, first open, or a lost webview preference. Legacy examples remain historical.
      if (e.seq <= afterSeq && !structured && !requiresHumanApproval(request)) continue;
      const key = requestKey(e.id, line);
      if (!answered.has(key)) out.push(key);
    }
  }
  return out;
}

function requestElementId(key: string): string {
  return `request-${key}`;
}

type Decide = (key: string, request: string, requester: string, approved: boolean, always?: boolean) => void;
type Respond = (key: string, request: string, requester: string, response: string) => Promise<void>;

/** Message text with REQUEST:, ADD_AI:, TASK:, and directive lines highlighted, with decision controls when supplied. */
function MessageBody({ event, agents = [], answered, deciding, decide, respond, commands, controls, original, autoApprovalKeys, autoApproves = false, reveal = false, writing = false, netrunner = false }: { event: ChatEvent; agents?: readonly AgentInfo[]; answered?: Map<string, RequestResolution>; deciding?: Set<string>; decide?: Decide; respond?: Respond; commands?: CommandActions; controls?: ControlActions; /** For a command's output report: the message whose command box it reports on. */ original?: ChatEvent; autoApprovalKeys?: ReadonlySet<string>; autoApproves?: boolean; reveal?: boolean; writing?: boolean; netrunner?: boolean }) {
  const text = event.text;
  const lines = text.split("\n");
  const fences = fencedBlocks(text);
  const receipt = commandRevealReceipt(event);
  const originalFence = receipt && original && original.sender !== "human" &&
    (original.kind === "message" || original.kind === "error")
    ? fencedBlocks(original.text)[receipt.blockIndex]
    : undefined;
  const originalShell = originalFence?.closed ? shellName(originalFence.lang) : null;
  const output = receipt ? {
    outcome: receipt.outcome,
    label: originalShell ?? "Command output",
    exitCode: receipt.exitCode,
    elapsedSeconds: receipt.elapsedSeconds,
  } : undefined;
  const fenceAt = new Map(fences.map((f, index) => [f.start, index]));
  const inside = new Set(fences.flatMap((f) => Array.from({ length: f.end - f.start }, (_, k) => f.start + 1 + k)));
  // Ordinary lines share one writing head and one cursor. Fenced cards have their own entrance.
  const prose = lines.map((line, index) => fenceAt.has(index) || inside.has(index) ? "" : line);
  const proseText = prose.join("\n");
  const written = useCardTyping(proseText, writing && netrunner, NETRUNNER_CONTENT_START_MS);
  const card = useMemo(() => skillResult(event), [event])
    ?? appHarnessResult(event, original, receipt, originalFence, originalShell);
  if (card) return <SkillResultCard card={card} />;
  let proseOffset = 0;
  const inlineProgress = (index: number, content: string): InlineProgress | undefined => {
    if (!writing || !netrunner) return undefined;
    const offset = Math.max(0, lines[index].indexOf(content));
    const visible = Math.max(0, written.length - proseOffset - offset);
    return { visible, cursor: Boolean(content) && written !== proseText && written.length >= proseOffset + offset && visible <= content.length };
  };
  return (
    <div className="body">
      {lines.map((line, i) => {
        if (i > 0) proseOffset += prose[i - 1].length + 1;
        const fi = fenceAt.get(i);
        if (fi !== undefined) {
          const fence = fences[fi];
          if (fence.closed && isStatusLanguage(fence.lang)) return <StatusBoxCard key={i} source={fence.code} at={event.ts} />;
          if (fence.closed && isWidgetLanguage(fence.lang)) return <WidgetCard key={i} source={fence.code} eventId={event.id} by={senderName(event.sender, [...agents], event.via)} at={event.ts} reveal={reveal} writing={writing && netrunner} order={fi} />;
          if (fence.closed && isWidgetEditLanguage(fence.lang)) return <WidgetEditCard key={i} source={fence.code} eventId={event.id} by={senderName(event.sender, [...agents], event.via)} at={event.ts} reveal={reveal} writing={writing && netrunner} order={fi} />;
          if (fence.closed && isSceneLanguage(fence.lang)) return <SceneChip key={i} source={fence.code} eventId={event.id} conversation={event.conversation} />;
          if (fence.closed && isMaterialLanguage(fence.lang)) return <MaterialCard key={i} source={fence.code} reveal={reveal} order={fi} writing={writing && netrunner} />;
          if (isMcpCall(fence)) return <McpCallBox key={i} event={event} code={fence.code} index={fi} />;
          if (isComputerControl(fence)) return <ComputerControlBox key={i} event={event} fence={fence} index={fi}
            actions={WINDOW_CONTROL && isLocalControlRequest(event) ? controls : undefined} />;
          const commandOutput = fence.closed && fence.lang === "text" ? output : undefined;
          const box = <CommandBox key={i} event={event} fence={fence} index={fi} reveal={reveal} writing={writing} netrunner={netrunner}
            output={commandOutput}
            actions={event.sender === "human" || !fence.closed ? undefined : commands} />;
          const commandKey = `${event.id}#${fi}`;
          if (event.via && shellName(fence.lang) && commands?.handled.get(commandKey) === "denied") {
            return (
              <details key={i} className="command-disclosure">
                <summary>{shellName(fence.lang)} · for {event.via}<span className="command-disclosure-status">Denied</span></summary>
                {box}
              </details>
            );
          }
          const promptShell = event.sender !== "human" && fence.closed ? shellName(fence.lang) : null;
          const promptOutcome = commands?.collapse.prompts.get(commandKey);
          const powerShellPrompt = promptShell === "PowerShell";
          const promptRunning = powerShellPrompt && !event.via && !promptOutcome && commands?.running.has(commandKey);
          const disclosure = commandDisclosure({
            promptShell,
            promptOutcome,
            running: commands?.running.has(commandKey),
            outputShell: commandOutput ? originalShell : null,
            outputOutcome: commandOutput?.outcome,
            collapseOutput: commands?.collapse.outputs.has(event.id),
          });
          const outcome = disclosure?.outcome ?? (promptRunning ? "running" : undefined);
          if (!outcome) return box;

          const label = disclosure?.label ?? "PowerShell command";
          const status = outcome === "running" ? "Running…" : outcome === "success" ? "Succeeded" : outcome === "failed" ? "Failed" : "Finished";
          return (
            <details key={i} className="command-disclosure">
              <summary id={powerShellPrompt ? powerShellSourceId(commandKey) : undefined}>{label}<span className="command-disclosure-status">{status}</span></summary>
              {box}
            </details>
          );
        }
        if (inside.has(i)) return null;
        if (event.sender === "human" && line.includes(ACTION_PREFIX)) return <div key={i}><WidgetActionLine text={line} /></div>;
        if (event.sender === "human" && line.includes(SCENE_ACTION_PREFIX)) return <div key={i}><SceneActionLine text={line} /></div>;
        if (/^\s*\(command ref [^\s#)]+#\d+\)\s*$/.test(line)) return null;
        const add = /^\s*ADD_AI:\s*(.*)$/i.exec(line);
        if (add && add[1].trim()) {
          return (
            <div key={i} className="addai-line">
              <span className="addai-label">ADD AI:</span> <Inline text={add[1]} agents={agents} progress={inlineProgress(i, add[1])} />
            </div>
          );
        }
        const workspace = /^\s*WORKSPACE:\s*(open|update|close)\s+(.+?)\s*$/i.exec(line);
        if (workspace) {
          return (
            <div key={i} className={`workspace-line workspace-${workspace[1].toLowerCase()}`}>
              <span className="workspace-line-badge">WORKSPACE</span>
              <span><b>{workspace[1].toLowerCase()}</b> <Inline text={workspace[2]} agents={agents} progress={inlineProgress(i, workspace[2])} /></span>
            </div>
          );
        }
        const task = parseTaskLine(line);
        if (task) {
          return (
            <div key={i} className={`task-line task-${task.kind}`}>
              <span className="task-line-badge">{task.badge}</span>
              <span className="task-line-text">
                <span className="task-line-verb">{task.verb}</span> <Inline text={task.arg} agents={agents} progress={inlineProgress(i, task.arg)} />
              </span>
            </div>
          );
        }
        const directive = parseDirectiveLine(line);
        if (directive) {
          return (
            <div key={i} className={`directive-line directive-${directive.kind}`}>
              <span className="directive-label">{directive.label}</span> <Inline text={directive.arg} agents={agents} progress={inlineProgress(i, directive.arg)} />
            </div>
          );
        }
        const m = /^\s*REQUEST:\s*(.*)$/i.exec(line);
        if (m && m[1].trim()) {
          const key = requestKey(event.id, i);
          return (
            <div key={i} id={requestElementId(key)} className="request">
              <span className="request-label">REQUEST:</span> <Inline text={m[1]} agents={agents} progress={inlineProgress(i, m[1])} />
              {decide && (
                <RequestActions
                  answer={answered?.get(key)}
                  pending={deciding?.has(key)}
                  automatic={autoApprovalKeys?.has(key)}
                  cloudReview={autoApproves && !event.via && event.ts >= Date.now() - STALE_AFTER_MS && !requiresHumanApproval(m[1]) && agents.some((agent) => agent.id === event.sender && agent.local_model)}
                  peer={autoApproves && !requiresHumanApproval(m[1]) ? event.via : undefined}
                  onDecide={(ok) => decide(key, m[1], event.sender, ok)}
                  onAlways={hasExactCommand(m[1]) ? () => decide(key, m[1], event.sender, true, true) : undefined}
                  onRespond={(response) => respond?.(key, m[1], event.sender, response) ?? Promise.resolve()}
                />
              )}
            </div>
          );
        }
        return <div key={i} className={line.trim() ? "line" : "gap"}><Inline text={line} agents={agents} progress={inlineProgress(i, line)} writingDelay={writing && !netrunner && line.trim() ? 160 + Math.min(i, 5) * 24 : undefined} /></div>;
      })}
    </div>
  );
}

/** System note text with Tasks: board updates and @mentions color-coded. */
function NoteBody({ text, agents, writing = false, netrunner = false }: { text: string; agents: readonly AgentInfo[]; writing?: boolean; netrunner?: boolean }) {
  const shown = useCardTyping(text, writing && netrunner, NETRUNNER_CONTENT_START_MS);
  const tasksNote = parseTasksNote(text, agents);
  if (!tasksNote) {
    return <Inline text={text} agents={agents} progress={writing && netrunner ? { visible: shown.length, cursor: shown !== text } : undefined} writingDelay={writing && !netrunner ? 160 : undefined} />;
  }
  return (
    <span className="note-tasks">
      <span className="note-tasks-prefix">Tasks:</span>
      {tasksNote.actor && (
        <span
          className="note-tasks-actor"
          style={tasksNote.actor.color ? { color: tasksNote.actor.color } : undefined}
        >
          {tasksNote.actor.name}
        </span>
      )}
      {tasksNote.clauses.map((clause, idx) => (
        <span key={idx} className={`task-clause task-${clause.kind}`}>
          <span className="task-clause-badge">{clause.badge}</span>
          <span className="task-clause-text">
            <Inline text={clause.text} agents={agents} />
            {clause.target && (
              <span
                className="task-clause-target"
                style={clause.target.color ? { color: clause.target.color } : undefined}
              >
                {clause.target.name}
              </span>
            )}
          </span>
        </span>
      ))}
      {tasksNote.progress && (
        <span className="note-tasks-progress">
          {tasksNote.progress.parts.map((part, idx) => (
            <Fragment key={idx}>
              {idx > 0 && " · "}
              <span className={`note-progress-part task-progress-${part.kind}`}>{part.text}</span>
            </Fragment>
          ))}
        </span>
      )}
    </span>
  );
}

type CommandEditTarget = {
  conversation: string;
  eventId: string;
  index: number;
  code: string;
  shell: string;
  opener: HTMLButtonElement;
};

type CommandActions = {
  collapse: { prompts: Map<string, CommandBoxOutput["outcome"]>; outputs: Set<string> };
  handled: Map<string, CommandState>;
  running: Set<string>;
  outcomes: Map<string, "success" | "failed">;
  run: (eventId: string, index: number) => void;
  /** Opens the native review for a linked computer's AI's box, then runs it here. */
  runLinked: (eventId: string, index: number) => void;
  edit: (eventId: string, index: number, fence: Fence, opener: HTMLButtonElement) => void;
  deny: (eventId: string, index: number, sender: string) => void;
  /** Whether "Always run" can be offered for this AI's boxes (it has Full capacity). */
  canAlwaysRun: (sender: string) => boolean;
  /** Runs this box and turns "Always run" on, so later boxes run without a click. */
  alwaysRun: (eventId: string, index: number) => void;
  chatAutoRun?: boolean;
  autoRunChat?: (eventId: string, index: number) => void;
};

type ControlActions = {
  handled: Map<string, "allowed" | "denied">;
  running: Set<string>;
  allow: (eventId: string, index: number) => void;
  deny: (eventId: string, index: number, sender: string) => void;
};

function commandRevealState(key: string, actions?: CommandActions): CommandRevealState {
  if (actions?.running.has(key)) return "running";
  const handled = actions?.handled.get(key);
  if (handled === "ran") return actions?.outcomes.get(key) ?? "unknown";
  return handled ?? "pending";
}

function commandRunHint(code: string): string {
  return needsAdmin(code)
    ? "Your computer shows its own administrator prompt. Consilium never sees your password. Output goes back to the AI that suggested the command."
    : "Run this now in the project folder. The output goes back to the AI that suggested it.";
}

/** A single, locally requested action on a selected window. It never exposes an Auto-run button. */
function ComputerControlBox({ event, fence, index, actions }: { event: ChatEvent; fence: Fence; index: number; actions?: ControlActions }) {
  const key = `${event.id}#${index}`;
  const label = computerControlLabel(fence.code);
  const state = actions?.handled.get(key);
  const running = actions?.running.has(key);
  return (
    <div id={commandElementId(key)} className="command-box computer-control-box">
      <div className="command-head">
        <span className="command-lang">Computer control · human approval required</span>
        <span className="command-actions">
          {state ? (
            <span className={`request-answer ${state === "allowed" ? "approved" : "denied"}`}>
              {state === "allowed" ? "Reviewed" : "Denied"}
            </span>
          ) : actions ? (
            <>
              <button type="button" className="btn small-btn approve" disabled={running} onClick={() => actions.allow(event.id, index)}
                title="Choose a window, then confirm the action in the native dialog.">
                {running ? "Reviewing…" : "Choose window…"}
              </button>
              <button type="button" className="btn small-btn deny" disabled={running} onClick={() => actions.deny(event.id, index, event.sender)}>
                Deny
              </button>
            </>
          ) : null}
        </span>
      </div>
      <div className="computer-control-summary">
        <strong>{label.title}</strong>
        <span>{label.detail}</span>
      </div>
    </div>
  );
}

function canEditCommand(event: ChatEvent, fence: Fence): boolean {
  return event.sender !== "human" && event.sender !== "consilium" && !event.via && fence.closed && runsOn(fence.lang, OS);
}

/** A linked computer's AI's box that this system can run, after a native review. */
function canRunLinked(event: ChatEvent, fence: Fence): boolean {
  return event.sender !== "human" && event.sender !== "consilium" && !!event.via && fence.closed && runsOn(fence.lang, OS);
}

/** A fenced code block. Shell blocks from an AI get Run and Deny; every block gets Copy. */
/** A small â†“ in the corner of a box whose content scrolls; jumps to its end, hides once there. */
function ScrollEndButton({ target }: { target: { current: HTMLElement | null } }) {
  const [show, setShow] = useState(false);
  useEffect(() => {
    const el = target.current;
    if (!el) return;
    const update = () => setShow(el.scrollHeight - el.scrollTop - el.clientHeight > 24);
    update();
    el.addEventListener("scroll", update, { passive: true });
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => {
      el.removeEventListener("scroll", update);
      ro.disconnect();
    };
  }, [target]);
  if (!show) return null;
  return (
    <button
      type="button"
      className="scroll-end-btn"
      onClick={() => target.current?.scrollTo({ top: target.current.scrollHeight, behavior: "smooth" })}
      title="Jump to the end of this box"
      aria-label="Jump to the end of this box"
    >
      {"\u2193"}
    </button>
  );
}

type CommandBoxOutput = {
  label: string;
  outcome: "success" | "failed" | "unknown";
  exitCode?: string;
  elapsedSeconds?: string;
};

function CommandBox({ event, fence, index, actions, reveal, writing, output, netrunner }: { event: ChatEvent; fence: Fence; index: number; actions?: CommandActions; reveal: boolean; writing: boolean; output?: CommandBoxOutput; netrunner: boolean }) {
  const [copied, setCopied] = useState(false);
  const preRef = useRef<HTMLPreElement>(null);
  const shell = shellName(fence.lang);
  // A box from an AI on this computer gets Run. One from a linked computer's AI says where it came
  // from, and offers Run here (reviewed natively every time) when this system can run it.
  const elsewhere = shell ? (event.via && event.sender !== "human" ? event.via : !runsOn(fence.lang, OS) ? shellSystem(fence.lang) : null) : null;
  const key = `${event.id}#${index}`;
  const state = actions?.handled.get(key);
  const running = actions?.running.has(key);
  const terminal = shell === "PowerShell" || output !== undefined;
  const copy = () => {
    void navigator.clipboard.writeText(fence.code).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    });
  };
  const content = (
    <>
      <div className="command-head">
        {output ? (
          <span className="command-lang command-receipt-meta">
            {output.label}
            {output.exitCode !== undefined ? ` · exit ${output.exitCode}` : ""}
            {output.elapsedSeconds !== undefined ? ` · ${output.elapsedSeconds}s` : ""}
          </span>
        ) : (
          <span className="command-lang">
            {shell ?? (fence.lang || "code")}
            {shell && needsAdmin(fence.code) ? " · admin" : ""}
            {elsewhere ? ` · for ${elsewhere}` : ""}
          </span>
        )}
        <span className="command-actions">
          {shell && actions && (state ? (
            <span className={`request-answer ${state === "ran" ? "approved" : state === "denied" ? "denied" : "unknown"}`}>{state === "ran" ? "✓ Ran" : state === "denied" ? "✕ Denied" : "Outcome unknown"}</span>
          ) : !elsewhere ? (
            <>
              <button type="button" className="btn small-btn approve" disabled={running} onClick={() => actions.run(event.id, index)}
                data-chat-hint={commandRunHint(fence.code)}>
                {running ? "Running…" : "Run"}
              </button>
              {!running && canEditCommand(event, fence) && (
                <button type="button" className="btn small-btn" data-chat-hint="Edit the command before reviewing it."
                  onClick={(click) => actions.edit(event.id, index, fence, click.currentTarget)}>
                  Edit
                </button>
              )}
              {actions.canAlwaysRun(event.sender) && !needsAdmin(fence.code) && (
                <button type="button" className="btn small-btn approve always" disabled={running} onClick={() => actions.alwaysRun(event.id, index)}
                  title="Run this now, and from now on run command boxes from Full-capacity AIs on this computer without asking. Admin commands and software installs still ask. Turn it off in Settings.">
                  Always run
                </button>
              )}
              {actions.autoRunChat && !actions.chatAutoRun && (
                <button type="button" className="btn small-btn autorun-chat" disabled={running} onClick={() => actions.autoRunChat?.(event.id, index)}
                  title="Run eligible command boxes automatically in this chat, after a warning.">
                  Auto-run this chat
                </button>
              )}
              <button type="button" className="btn small-btn deny" disabled={running} onClick={() => actions.deny(event.id, index, event.sender)} data-chat-hint="Tell the AI to skip this command.">
                Deny
              </button>
            </>
          ) : canRunLinked(event, fence) ? (
            <button type="button" className="btn small-btn approve" disabled={running} onClick={() => actions.runLinked(event.id, index)}
              data-chat-hint={`Review this command from ${event.via}, then run it on this computer.`}>
              {running ? "Reviewing or running…" : "Run here…"}
            </button>
          ) : null)}
          <button type="button" className="btn small-btn copy" onClick={copy}
            data-chat-hint={output ? "Copy this command output." : shell ? "Copy the command to paste into your own terminal" : "Copy this code block."}>
            {copied ? "✓ Copied" : "Copy"}
          </button>
        </span>
      </div>
      <pre ref={preRef}><code>{writing && (netrunner || terminal && fence.closed)
        ? <CardWriting text={fence.code} enabled cursor={netrunner} delay={netrunner ? (terminal ? netrunnerNestedWritingDelay(index) : NETRUNNER_CONTENT_START_MS) : 340 + Math.min(index, 5) * 24} />
        : fence.code}</code></pre>
      <ScrollEndButton target={preRef} />
    </>
  );
  return (
    <div
      id={commandElementId(key)}
      className={`command-box${shell ? " shell" : ""}`}
      data-reveal={terminal ? "command" : undefined}
      data-reveal-active={terminal && reveal ? "true" : undefined}
      data-reveal-nested={terminal ? "true" : undefined}
      data-reveal-command-state={terminal ? output?.outcome ?? commandRevealState(key, actions) : undefined}
      style={terminal ? nestedRevealStyle(index) : undefined}
    >
      {terminal ? <CardReveal>{content}</CardReveal> : content}
    </div>
  );
}

/** True when a REQUEST names an exact admin or install command, which "Always allow" can save. */
function hasExactCommand(request: string): boolean {
  return /(ELEVATED|INSTALL)_COMMAND_JSON:\s*"/.test(request);
}

function RequestActions({ answer, pending, automatic, cloudReview, peer, onDecide, onAlways, onRespond }: { answer?: RequestResolution; pending?: boolean; automatic?: boolean; cloudReview?: boolean; peer?: string | null; onDecide: (approved: boolean) => void; onAlways?: () => void; onRespond: (response: string) => Promise<void> }) {
  const [response, setResponse] = useState("");
  if (answer !== undefined) {
    const label =
      answer === "approved" ? "✓ Approved" : answer === "denied" ? "✕ Denied" : answer === "withdrawn" ? "– Withdrawn: no longer needed" : "↪ Responded";
    return <span className={`request-answer ${answer}`} aria-live="polite">{label}</span>;
  }
  const submitResponse = async () => {
    if (!response.trim() || pending) return;
    try {
      await onRespond(response.trim());
      setResponse("");
    } catch {
      // The parent keeps the text in place and shows the send error above the composer.
    }
  };
  return (
    <span className="request-actions">
      {(automatic || cloudReview || peer) && <span className="request-answer waiting" aria-live="polite">{cloudReview ? "Awaiting cloud review" : automatic ? "Auto-approval pending" : `Awaiting approval on ${peer}`}</span>}
      <button title="Say yes: posts “Approved: …” to the council so the AI that asked can go ahead" type="button" className="btn small-btn approve" disabled={pending} onClick={() => onDecide(true)} aria-label="Approve this request">
        {pending ? "Sending…" : automatic || cloudReview ? "Approve now" : "Approve"}
      </button>
      {onAlways && (
        <button title="Approve, and remember this exact command on this computer so no AI has to ask for it again. Remove it any time in Settings → Saved approvals." type="button" className="btn small-btn approve always" disabled={pending} onClick={onAlways} aria-label="Approve and always allow this exact command">
          Always allow
        </button>
      )}
      <button title="Say no: posts “Denied: …” to the council so the AI that asked won't do it" type="button" className="btn small-btn deny" disabled={pending} onClick={() => onDecide(false)} aria-label="Deny this request">
        Deny
      </button>
      <span className="request-response">
        <input
          value={response}
          disabled={pending}
          onChange={(event) => setResponse(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              void submitResponse();
            }
          }}
          placeholder="Write a response…"
          aria-label="Write a custom response to this request"
        />
        <button title="Send this response to the AI that asked" type="button" className="btn small-btn respond" disabled={pending || !response.trim()} onClick={() => void submitResponse()}>
          Respond
        </button>
      </span>
    </span>
  );
}

type PendingItem =
  | { kind: "tool"; key: string; event: ChatEvent; review: InboxReview }
  | { kind: "request"; key: string; event: ChatEvent; text: string }
  | { kind: "command"; key: string; event: ChatEvent; index: number; fence: Fence }
  | { kind: "control"; key: string; event: ChatEvent; index: number; fence: Fence };

function TrayCommand({ item, commands, reveal, writing, netrunner }: {
  item: Extract<PendingItem, { kind: "command" }>;
  commands: CommandActions;
  reveal: boolean;
  writing: boolean;
  netrunner: boolean;
}) {
  const powerShell = shellName(item.fence.lang) === "PowerShell";
  const running = commands.running.has(item.key);
  const content = (
    <>
      <pre><code>{powerShell && writing && reveal
        ? <CardWriting text={item.fence.code} enabled cursor={netrunner} delay={netrunner ? NETRUNNER_CONTENT_START_MS : 160} />
        : item.fence.code}</code></pre>
      <span className="request-actions">
        <button type="button" className="btn small-btn approve" disabled={running} onClick={() => commands.run(item.event.id, item.index)}
          data-chat-hint={commandRunHint(item.fence.code)}>
          {running ? "Running…" : "Run"}
        </button>
        {!running && !commands.handled.has(item.key) && canEditCommand(item.event, item.fence) && (
          <button type="button" className="btn small-btn" data-chat-hint="Edit the command before reviewing it."
            onClick={(click) => commands.edit(item.event.id, item.index, item.fence, click.currentTarget)}>
            Edit
          </button>
        )}
        <button type="button" className="btn small-btn deny" disabled={running} onClick={() => commands.deny(item.event.id, item.index, item.event.sender)} data-chat-hint="Tell the AI to skip this command.">
          Deny
        </button>
      </span>
    </>
  );
  return (
    <div
      className="request-tray-body command-tray"
      data-reveal={powerShell ? "command" : undefined}
      data-reveal-active={powerShell && reveal ? "true" : undefined}
      data-reveal-command-state={powerShell ? commandRevealState(item.key, commands) : undefined}
    >
      {powerShell ? <CardReveal>{content}</CardReveal> : content}
    </div>
  );
}

function TrayControl({ item, controls }: {
  item: Extract<PendingItem, { kind: "control" }>;
  controls: ControlActions;
}) {
  const label = computerControlLabel(item.fence.code);
  const running = controls.running.has(item.key);
  return (
    <div className="request-tray-body command-tray computer-control-tray">
      <div className="computer-control-summary"><strong>{label.title}</strong><span>{label.detail}</span></div>
      <span className="request-actions">
        <button type="button" className="btn small-btn approve" disabled={running} onClick={() => controls.allow(item.event.id, item.index)}
          title="Choose a window, then confirm the action in the native dialog.">
          {running ? "Reviewing…" : "Choose window…"}
        </button>
        <button type="button" className="btn small-btn deny" disabled={running} onClick={() => controls.deny(item.event.id, item.index, item.event.sender)}>
          Deny
        </button>
      </span>
    </div>
  );
}

/** How long the mouse rests on the folded request tray before it opens, so passing over it does nothing. */
const TRAY_PEEK_MS = 180;
/** The tray grows upwards, which puts its buttons under a still mouse. They take no clicks until it has settled. */
const TRAY_ARM_MS = 450;

/** The waiting requests and commands, one at a time, pinned above the message box. */
function RequestTray({ items, index, agents, answered, deciding, decide, respond, commands, controls, onFocus, onShow, onToolReview, autoRun, autoApprovalKeys, autoApproves, arrivals, reveal, writing, netrunner }: {
  items: PendingItem[];
  index: number;
  agents: AgentInfo[];
  answered: Map<string, RequestResolution>;
  deciding: Set<string>;
  decide: Decide;
  respond: Respond;
  commands: CommandActions;
  controls: ControlActions;
  onFocus: (index: number) => void;
  onShow: (item: PendingItem) => void;
  onToolReview: (review: InboxReview) => void;
  /** Auto-run is on (for every chat or this one): start minimized, since boxes run by themselves. */
  autoRun: boolean;
  autoApprovalKeys: ReadonlySet<string>;
  autoApproves: boolean;
  arrivals: CardArrivals;
  reveal: boolean;
  writing: boolean;
  netrunner: boolean;
}) {
  const [collapsed, setCollapsed] = useState(autoRun);
  // Follow auto-run when it is switched on or off; the ▴/▾ button still overrides it until then.
  useEffect(() => setCollapsed(autoRun), [autoRun]);
  // While folded, resting the mouse on the tray opens it until the mouse leaves; ▴ keeps it open.
  const [peek, setPeek] = useState(false);
  const [armed, setArmed] = useState(false);
  const over = useRef(false);
  const peekTimer = useRef(0);
  const inner = useRef<HTMLDivElement>(null);
  useEffect(() => () => window.clearTimeout(peekTimer.current), []);
  useEffect(() => {
    const leaveWindow = () => {
      over.current = false;
      window.clearTimeout(peekTimer.current);
      if (!inner.current?.contains(document.activeElement)) setPeek(false);
    };
    document.documentElement.addEventListener("mouseleave", leaveWindow);
    window.addEventListener("blur", leaveWindow);
    return () => {
      document.documentElement.removeEventListener("mouseleave", leaveWindow);
      window.removeEventListener("blur", leaveWindow);
    };
  }, []);
  useEffect(() => {
    setArmed(false);
    if (!peek) return;
    const timer = window.setTimeout(() => setArmed(true), TRAY_ARM_MS);
    return () => window.clearTimeout(timer);
  }, [peek]);
  const open = !collapsed || peek;
  const enter = (event: React.PointerEvent) => {
    if (event.pointerType === "touch") return;
    over.current = true;
    window.clearTimeout(peekTimer.current);
    if (collapsed) peekTimer.current = window.setTimeout(() => setPeek(true), TRAY_PEEK_MS);
  };
  const leave = () => {
    over.current = false;
    window.clearTimeout(peekTimer.current);
    // Someone typing an answer keeps the tray open until they click elsewhere.
    if (!inner.current?.contains(document.activeElement)) setPeek(false);
  };
  const toggle = () => {
    window.clearTimeout(peekTimer.current);
    setPeek(false);
    setCollapsed((c) => !c);
  };
  const item = items[index];
  // A focused action can disappear when its request is answered without dispatching blur. If the
  // pointer has also left, reconcile the temporary opening with the real focus owner.
  useEffect(() => {
    if (!over.current && !inner.current?.contains(document.activeElement)) setPeek(false);
  }, [item?.key]);
  if (!item) return null;
  const from = senderName(item.event.sender, agents);
  const many = items.length > 1;
  return (
    <div className={`request-tray${open ? "" : " collapsed"}`} role="region" aria-label="Waiting requests" onPointerEnter={enter} onPointerLeave={leave}>
      <div className="request-tray-head">
        <span className="request-tray-count" aria-live="polite">
          {items.length} waiting
        </span>
        <span className="request-tray-from">
          {item.kind === "request" ? "Request" : item.kind === "control" ? "Computer control" : item.kind === "tool" ? "Tool call" : "Command"} {index + 1} of {items.length} · from {from}
        </span>
        <span className="spacer" />
        <button type="button" className="btn small-btn" disabled={!many} onClick={() => onFocus(index - 1)} title="Previous waiting request" aria-label="Previous request">‹</button>
        <button type="button" className="btn small-btn" disabled={!many} onClick={() => onFocus(index + 1)} title="Next waiting request" aria-label="Next request">›</button>
        <button type="button" className="btn small-btn" onClick={() => onShow(item)} title="Scroll the chat to this request so you can read the message around it">Show in chat</button>
        <button type="button" className="btn small-btn" onClick={toggle} title={collapsed ? "Keep the request open" : "Hide the request; the count stays"} aria-expanded={open}>
          {collapsed ? "▴" : "▾"}
        </button>
      </div>
      <div className="request-tray-expansion" data-open={open ? "true" : "false"} aria-hidden={!open}>
        <div ref={inner} className="request-tray-expansion-inner" inert={!collapsed || (peek && armed) ? undefined : true}
          onBlur={(event) => { if (!over.current && !event.currentTarget.contains(event.relatedTarget)) setPeek(false); }}>
          {item.kind === "request" && (
            <div className="request request-tray-body">
              <div className="request-tray-text"><span className="request-label">REQUEST:</span> <Inline text={item.text} agents={agents} /></div>
              <RequestActions
                key={item.key}
                answer={answered.get(item.key)}
                pending={deciding.has(item.key)}
                automatic={autoApprovalKeys.has(item.key)}
                cloudReview={autoApproves && !item.event.via && !requiresHumanApproval(item.text) && agents.some((agent) => agent.id === item.event.sender && agent.local_model)}
                peer={autoApproves && !requiresHumanApproval(item.text) ? item.event.via : undefined}
                onDecide={(ok) => decide(item.key, item.text, item.event.sender, ok)}
                onAlways={hasExactCommand(item.text) ? () => decide(item.key, item.text, item.event.sender, true, true) : undefined}
                onRespond={(response) => respond(item.key, item.text, item.event.sender, response)}
              />
            </div>
          )}
          {item.kind === "command" && (
            <RevealOnArrival key={item.key} arrivals={arrivals} eventId={item.event.id} surface={`tray:${item.key}`} enabled={reveal}>
              {(active) => <TrayCommand item={item} commands={commands} reveal={active} writing={writing} netrunner={netrunner} />}
            </RevealOnArrival>
          )}
          {item.kind === "tool" && (
            <div className="request-tray-body command-tray">
              <pre><code>{item.review.item.label}</code></pre>
              <span className="request-actions">
                <button type="button" className="btn small-btn" onClick={() => onToolReview(item.review)}>Review tool call</button>
              </span>
            </div>
          )}
          {item.kind === "control" && <TrayControl item={item} controls={controls} />}
        </div>
      </div>
    </div>
  );
}

function agentState(a: AgentInfo): "ready" | "signin" | "missing" | "benched" {
  if (a.available && a.benched_until && a.benched_until > Date.now()) return "benched";
  return a.available ? "ready" : a.path ? "signin" : "missing";
}

/** Out of usage: benched by Consilium, or its whole-plan allowance reads 0%. A model at 0%
 *  whose plan still has room isn't exhausted, since the AI can switch model. */
function isExhausted(a: AgentInfo): boolean {
  if (isLocalOffline(a)) return false;
  if (agentState(a) === "benched") return true;
  if (a.id === "gemini" && a.gemini_lowest_retry) return false;
  const u = a.usage;
  if (!u) return false;
  return (u.overall?.remaining_percent ?? u.remaining_percent) <= 0;
}

function attachmentIcon(kind: string): string {
  return kind === "image" ? "🖼" : kind === "pdf" ? "📕" : kind === "text" ? "📄" : "📎";
}

function fileSize(bytes: number): string {
  return bytes >= 1048576 ? `${(bytes / 1048576).toFixed(1)} MB` : bytes >= 1024 ? `${Math.round(bytes / 1024)} KB` : `${bytes} B`;
}

/** When this bar's usage limit resets. If the bar is at 0% (out of usage), it only resets when
 * all exhausted windows (0% left) reset, so it picks the latest verified reset among the exhausted windows.
 * If usage remains (> 0%), it shows the next window that replenishes (< 100% left). */
function nextReset(windows: UsageWindow[], remainingPercent?: number): number | null {
  const now = Date.now();
  if (remainingPercent === 0) {
    const exhausted = windows.filter((w) => (w.remaining_percent ?? 0) === 0);
    const targets = exhausted.length > 0 ? exhausted : windows;
    const resets = targets.map((w) => w.resets_at ?? 0).filter((t) => t > now);
    return resets.length > 0 ? Math.max(...resets) : null;
  }
  const used = windows.filter((w) => (w.remaining_percent ?? 100) < 100);
  const targets = used.length > 0 ? used : windows;
  const ahead = targets.map((w) => w.resets_at ?? 0).filter((t) => t > now);
  return ahead.length ? Math.min(...ahead) : null;
}

function UsageBar({ label, percent, windows, aria, note }: { label: string; percent: number; windows: UsageWindow[]; aria: string; note?: string }) {
  const remaining = Math.max(0, Math.min(100, Math.round(percent)));
  const color = `hsl(${remaining * 1.2} 72% 46%)`;
  const reset = nextReset(windows, remaining);
  const details = windows
    .map((w) => `${w.label}: ${w.remaining_percent}% left${w.resets_at ? `, resets ${resetTime(w.resets_at)}` : ""}`)
    .join("\n");
  return (
    <div className="usage-row" title={note ? `${note}\n${details}` : details}>
      <div className="usage-label">
        <span className="usage-name">{label}</span>
        <b className="usage-value">{remaining}%</b>
        {reset && <small className="usage-reset">resets {resetTime(reset)}</small>}
      </div>
      <div
        className="usage-track"
        role="meter"
        aria-label={aria}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={remaining}
        aria-valuetext={`${remaining}% left. ${details}`}
      >
        <span style={{ width: `${remaining}%`, backgroundColor: color }} />
      </div>
    </div>
  );
}

/** The model in use, with the AI's whole plan underneath; for ChatGPT, the reset forecast if on. */
/** Password field for an API-key AI. The key goes straight to the backend and is never shown again. */
function ApiKeyField({ agent, onSaved, onError }: { agent: AgentInfo; onSaved: () => void; onError: (e: string) => void }) {
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  async function save(value: string) {
    setBusy(true);
    try {
      await api.setApiKey(agent.id, value);
      setKey("");
      onSaved();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <span className="apikey-field">
      <input
        type="password"
        autoComplete="off"
        spellCheck={false}
        placeholder={agent.path ? "Replace key…" : "API key"}
        value={key}
        onChange={(e) => setKey(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && key.trim() && save(key)}
      />
      <button title="Check this API key with the provider and save it on this computer only" className="btn ghost small-btn" disabled={busy || !key.trim()} onClick={() => save(key)}>
        {busy ? "Checking…" : "Save"}
      </button>
      {agent.path && (
        <button title="Delete the saved API key for this AI" className="link danger-link" disabled={busy} onClick={() => save("")}>
          remove key
        </button>
      )}
    </span>
  );
}

function usagePeriod(window: UsageWindow): "session" | "weekly" | "other" {
  const label = window.label.toLowerCase().replace(/[-_]+/g, " ").trim();
  if (/^(?:(?:current )?session|(?:5|five) hours?|5h)(?:$|\s)/.test(label)) return "session";
  if (/^(?:weekly|(?:7|seven) days?)(?:$|\s)/.test(label)) return "weekly";
  return "other";
}

function UsagePeriod({ agent, label, windows }: { agent: AgentInfo; label: string; windows: UsageWindow[] }) {
  const reasonId = useId();
  const unavailableReason = agent.tool + " did not report this usage window";
  return windows.length ? (
    <UsageBar label={label} percent={Math.min(...windows.map((window) => window.remaining_percent))}
      windows={windows} aria={`${agent.name} ${label.toLowerCase()} usage remaining`} />
  ) : (
    <div className="usage-row" data-tip={unavailableReason}>
      <div className="usage-label">
        <span className="usage-name">{label}</span>
        <span className="usage-value usage-unavailable" tabIndex={0}
          aria-describedby={reasonId} data-tip-focus>Unavailable</span>
        <span className="visually-hidden" id={reasonId}>{unavailableReason}</span>
      </div>
    </div>
  );
}

function UsageMeter({ agent, forecast, claudeResets }: { agent: AgentInfo; forecast?: ResetForecast | null; claudeResets?: ClaudeResetHistory | null }) {
  const usage = agent.usage;
  const announcement = resetAnnouncement(forecast?.official);
  const model = usage?.model;
  const plan = usage?.overall?.windows ?? (model ? [] : usage?.windows ?? []);
  return (
    <div className="usage-meter">
      <UsagePeriod agent={agent} label="Current session" windows={plan.filter((window) => usagePeriod(window) === "session")} />
      <UsagePeriod agent={agent} label="Overall weekly" windows={plan.filter((window) => usagePeriod(window) === "weekly")} />
      {plan.filter((window) => usagePeriod(window) === "other").map((window, index) => (
        <UsageBar key={`${window.label}-${index}`} label={window.label} percent={window.remaining_percent}
          windows={[window]} aria={`${agent.name} ${window.label} usage remaining`} />
      ))}
      {model && !model.shared && (
        <UsageBar
          label={`${model.label} · model limit`}
          percent={model.remaining_percent}
          windows={model.windows}
          aria={`${model.label} usage remaining`}
        />
      )}
      {resetsAvailableLabel(usage) && (
        <div className="usage-forecast usage-resets-available" title="Usage resets granted to this account that haven't been used yet, as reported by its own CLI">
          <span className="usage-forecast-summary">{resetsAvailableLabel(usage)}</span>
        </div>
      )}
      {forecast && !resetsAvailableLabel(usage) && (
        <div className="usage-forecast" title={`Unofficial estimate${forecast.confidence ? `, ${forecast.confidence} confidence` : ""}. Not affiliated with OpenAI.`}>
          <span className="usage-forecast-summary" title={announcement ?? undefined}>
            {announcement
              ? `Reset announced: ${announcement}`
              : `Global reset: ${forecast.chance_24h ?? "?"}% chance in 24 h${forecast.chance_48h != null ? ` (${forecast.chance_48h}% in 48 h)` : ""}`}
          </span>
          <button title="Open codex-reset.com, the unofficial source of the reset forecast" className="link" onClick={() => openUrl(FORECAST_SITE)}>
            data: codex-reset.com
          </button>
        </div>
      )}
      {claudeResets && claudeResets.last_reset_at != null && (
        <div
          className="usage-forecast"
          title={`Claude Code resets announced by Anthropic${claudeResets.reset_count != null ? ` (${claudeResets.reset_count} so far)` : ""}. History only, not a forecast. Data: claude-resets.com, CC BY 4.0. Not affiliated with Anthropic.`}
        >
          <span className="usage-forecast-summary">
            {`Last reset ${((Date.now() - claudeResets.last_reset_at) / 86_400_000).toFixed(1)} days ago`}
            {claudeResets.mean_gap_days != null ? ` \u00b7 avg gap ${claudeResets.mean_gap_days.toFixed(1)} days` : ""}
          </span>
          <button title="Open claude-resets.com, the unofficial source of the Claude reset history" className="link" onClick={() => openUrl(CLAUDE_RESETS_SITE)}>
            data: claude-resets.com
          </button>
        </div>
      )}
    </div>
  );
}

/** "3:40 PM", or "Mon 3:40 PM" when it isn't today. */
function resetTime(ts: number): string {
  const d = new Date(ts);
  const time = clockShort(d);
  return d.toDateString() === new Date().toDateString() ? time : `${day(d)} ${time}`;
}

/** Hovering the card previews its settings. Activating the member name opens them for interaction. */
function CouncilControlTree({ name, label, menuLabel, description, card, children, onClose, pickerOpen }: {
  name: string;
  label?: React.ReactNode;
  menuLabel?: string;
  description?: string;
  card: React.RefObject<HTMLDivElement | null>;
  children: React.ReactNode;
  onClose?: () => void;
  pickerOpen?: boolean;
}) {
  const [mode, setMode] = useState<"hover" | "active" | null>(null);
  const [position, setPosition] = useState<{ left: number; top: number; side: "left" | "right" } | null>(null);
  const panelId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const timer = useRef<number | undefined>(undefined);
  const focusOnOpen = useRef(false);
  const onCloseRef = useRef(onClose);
  useEffect(() => { onCloseRef.current = onClose; }, [onClose]);

  const clearTimer = useCallback(() => window.clearTimeout(timer.current), []);
  const close = useCallback(() => {
    clearTimer();
    focusOnOpen.current = false;
    setMode(null);
    setPosition(null);
    onCloseRef.current?.();
  }, [clearTimer]);

  const place = useCallback(() => {
    const rect = card.current?.getBoundingClientRect();
    if (!rect || !trigger.current) return;
    // A preview for a scrolled-away harness must not capture the next row’s Run action.
    const list = menuLabel && card.current?.closest(".harness-rows")?.getBoundingClientRect();
    if (list && (rect.bottom <= list.top || rect.top >= list.bottom)) return close();
    const width = Math.min(244, window.innerWidth - 24);
    const height = panel.current?.getBoundingClientRect().height ?? 170;
    const side = rect.right + 8 + width <= window.innerWidth - 12 ? "right" : "left";
    const left = side === "right" ? rect.right + 8 : Math.max(12, rect.left - width - 8);
    const top = Math.max(12, Math.min(rect.top, window.innerHeight - height - 12));
    setPosition((previous) => previous?.left === left && previous.top === top && previous.side === side
      ? previous : { left, top, side });
  }, [card, close, menuLabel]);

  const leave = useCallback((event: { pointerType: string; relatedTarget: EventTarget | null }) => {
    if (event.pointerType === "touch") return;
    clearTimer();
    if (mode !== "hover") return;
    const next = event.relatedTarget;
    if (next instanceof Node && (card.current?.contains(next) || panel.current?.contains(next))) return;
    if (next instanceof Element && next.closest(".harness-row-trigger")) return close();
    timer.current = window.setTimeout(close, FOLDER_HOVER_CLOSE_MS);
  }, [card, clearTimer, close, mode]);

  useEffect(() => {
    const element = card.current;
    if (!element) return;
    const enter = (event: PointerEvent) => {
      if (event.pointerType === "touch") return;
      clearTimer();
      if (!mode) timer.current = window.setTimeout(() => {
        // Expanding or scrolling a list can place another row under a stationary
        // mouse. Never cover the menu a keyboard or click already opened.
        if (!document.querySelector('.council-control-popover[data-active="true"]')) setMode("hover");
      }, FOLDER_HOVER_OPEN_MS);
    };
    element.addEventListener("pointerenter", enter);
    element.addEventListener("pointerleave", leave);
    return () => {
      clearTimer();
      element.removeEventListener("pointerenter", enter);
      element.removeEventListener("pointerleave", leave);
    };
  }, [card, clearTimer, leave, mode]);

  useLayoutEffect(() => {
    if (!mode) return;
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [mode, place]);

  useLayoutEffect(() => {
    if (!position || !panel.current) return;
    place();
    if (!focusOnOpen.current) return;
    focusOnOpen.current = false;
    panel.current.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, [mode, place, position]);

  useEffect(() => {
    if (!mode) return;
    const dismissOutside = (event: Event) => {
      const target = event.target;
      if (!(target instanceof Element) || target.closest(".picker-popover")) return;
      if (!card.current?.contains(target) && !panel.current?.contains(target)) close();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || pickerOpen) return;
      const restoreFocus = panel.current?.contains(document.activeElement);
      close();
      if (restoreFocus) trigger.current?.focus();
    };
    window.addEventListener("pointerdown", dismissOutside);
    if (mode === "active" || menuLabel) window.addEventListener("focusin", dismissOutside);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", dismissOutside);
      window.removeEventListener("focusin", dismissOutside);
      window.removeEventListener("keydown", onKey);
    };
  }, [mode, card, close, pickerOpen, menuLabel]);

  return (
    <>
      <button
        ref={trigger}
        type="button"
        className="council-name-trigger"
        aria-label={menuLabel ?? `${name} settings`}
        aria-description={description}
        aria-haspopup={menuLabel ? "menu" : undefined}
        aria-expanded={!!mode}
        aria-controls={position ? panelId : undefined}
        onKeyDown={(event) => {
          if (menuLabel && event.key === "ArrowDown") {
            event.preventDefault();
            event.currentTarget.click();
          }
        }}
        onClick={() => {
          clearTimer();
          if (mode === "active") close();
          else {
            focusOnOpen.current = true;
            setMode("active");
          }
        }}
      >
        {label ?? name}
      </button>
      {mode && position && createPortal(
        <div
          ref={panel}
          className="council-control-popover"
          data-active={mode === "active"}
          data-side={position.side}
          style={{ left: position.left, top: position.top }}
          onPointerEnter={clearTimer}
          onPointerLeave={leave}
          onPointerDown={() => { if (mode === "hover") setMode("active"); }}
        >
          <div id={panelId} className="council-control-panel folder-panel" role="group" aria-label={`${name} settings`}>
            <div className="folder-panel-head"><CardWriting text={`${name} settings`} enabled={document.documentElement.dataset.effects !== "off"} delay={150} /></div>
            <div className="council-control-list">{children}</div>
          </div>
        </div>,
        document.body,
      )}
    </>
  );
}

/** Harness rows share the Council's hover, keyboard, touch and flyout placement behavior. */
function HarnessRow({ harness, agents: ready, open, versionMark }: {
  versionMark?: React.ReactNode;
  harness: Harness;
  agents: AgentInfo[];
  open: (agent?: string) => void;
}) {
  const card = useRef<HTMLDivElement>(null);
  const agents = pilotsFor(harness, ready);
  const runner = agents.find((a) => a.id === harness.agent);
  const runnerState = runner ? (runner.local_power === "off" ? "Off" : runner.local_power === "starting" ? "Starting…" : "") : "";
  const runnerLabel = runner ? `${runner.name}${runnerState ? ` (${runnerState})` : ""}` : "";
  return <div ref={card} role="listitem" className="harness-row-trigger">
    <CouncilControlTree name={harness.name} card={card} menuLabel={pilotLabel(harness.name)}
      description={runnerLabel || (harness.agent ? "AI unavailable" : "No pilot assigned")} label={<>
      <HarnessIcon id={harness.id} />
      <span className="council-control-text">
        <b>{harness.name}{harness.kind === "builtin" && versionMark}</b>
        <small><span className="pilot-action">{harness.kind === "builtin" ? "Free · Local AIs" : PILOT_ACTION}</span>
          {runner ? ` · ${runnerLabel}` : harness.agent ? " · AI unavailable" : ""}</small>
      </span>
      <span className="council-control-caret" aria-hidden="true">›</span>
    </>}>
      <PilotOptions agents={agents} name={harness.name} value={harness.agent} choose={open}>
        <button type="button" role="menuitem" tabIndex={-1} className="council-control-action" onClick={() => open()}>
          <span className="council-control-icon update" aria-hidden="true">▶</span>
          <span className="council-control-text"><b>Run or manage…</b>
            <small>{runnerLabel || (harness.agent ? "AI unavailable" : "No ready pilot assigned")}</small></span>
        </button>
        <div className="harness-pilot-heading">{PILOT_ACTION}</div>
      </PilotOptions>
    </CouncilControlTree>
  </div>;
}

function AgentDot({
  agent,
  transfer,
  onSetup,
  onUpdate,
  onRetry,
  check,
  forecast,
  claudeResets,
  isWorking,
  isFrozen,
  load,
  controls,
  onPowerChanged,
  onError,
  conversation,
  onControlsClose,
  pickerOpen,
  localPriority,
}: {
  agent: AgentInfo;
  onSetup: (a: AgentInfo) => void;
  onUpdate: (a: AgentInfo) => void;
  onRetry: (a: AgentInfo) => void;
  /** Refresh after a local model is turned on or off. */
  onPowerChanged?: () => void | Promise<void>;
  /** The open conversation, for local-model status notes. */
  conversation?: string | null;
  onError?: (message: string) => void;
  check?: CheckResult | "running";
  forecast?: ResetForecast | null;
  claudeResets?: ClaudeResetHistory | null;
  isWorking?: boolean;
  isFrozen?: boolean;
  /** Share of the whole PC (0-100) this AI's processes are using right now; undefined when none run. */
  load?: number;
  /** Stop/start, model and access buttons in the member settings panel. */
  controls?: React.ReactNode;
  /** Clears any nested picker state when the card's control tree closes. */
  onControlsClose?: () => void;
  pickerOpen?: boolean;
  localPriority?: { position: number; favorite: boolean };
  transfer?: TransferState;
}) {
  const card = useRef<HTMLDivElement>(null);
  const state = agentState(agent);
  const localOffline = isLocalOffline(agent);
  const [showCheck, setShowCheck] = useState(false);
  const canCheck = IN_APP && agent.local_model && agent.local_power;
  const exhausted = isExhausted(agent);
  const dotClass = isFrozen
    ? "dot-frozen"
    : isWorking
    ? "dot-working"
    : `dot-${state}`;
  const label = isFrozen
    ? "Stalled / frozen"
    : isWorking
    ? "Working…"
    : { ready: "Ready", signin: "Not signed in", missing: "Not installed", benched: "Out of usage" }[state];
  const providerHint = isFrozen
    ? "Stalled: no provider activity for 25 seconds"
    : isWorking
    ? "Generating response…"
    : agent.update_available
    ? `${agent.tool} ${agent.version ?? ""}; ${agent.latest_version} available from ${agent.update_source ?? "the publisher"}`
    : agent.update_check_error
    ? `${agent.tool} ${agent.version ?? ""}; latest version not checked: ${agent.update_check_error}`
    : agent.hint || `${agent.tool} ${agent.version ?? ""}${agent.update_source ? ` · ${agent.update_source}` : ""}`;
  return (
    <div
      ref={card}
      className={`agent agent-${agent.id}${exhausted ? " agent-exhausted" : ""}${localOffline ? " agent-exhausted agent-local-off" : ""}${isWorking ? " agent-working" : ""}${isFrozen ? " agent-frozen" : ""}${controls ? " has-controls" : ""}`}
      data-hud-node={agent.id.toUpperCase()}
    >
      {localPriority?.favorite ? (
        // The favourite local AI's gold star sits in the gap beside the dot, so the name keeps
        // its room. It is beside the dot, not inside it, so it stays still while the dot pulses.
        <span className="dot-slot">
          <span className={`dot ${dotClass}`} />
          <span className="agent-favorite-star" aria-hidden="true" title="Favorite local AI: started first when the cloud AIs run out or a local AI is called for">{"\u2605"}</span>
        </span>
      ) : (
        <span className={`dot ${dotClass}`} />
      )}
      <span className="agent-name">
        {localPriority && (
          <span className="agent-local-priority" title={`Backup position ${localPriority.position}${localPriority.favorite ? " · Favorite" : ""}`}>
            {/* The favourite is always first, so its star says it; the others show their place. */}
            {!localPriority.favorite && <span aria-hidden="true">#{localPriority.position}</span>}
            <span className="visually-hidden">{localPriority.favorite ? "Favorite. " : ""}Backup position {localPriority.position}. </span>
          </span>
        )}
        {controls ? <CouncilControlTree name={agent.name} card={card} onClose={onControlsClose} pickerOpen={pickerOpen}>
          {controls}
          {canCheck && (
            <button type="button" className="council-control-action" aria-haspopup="dialog" onClick={() => setShowCheck(true)}>
              <span className="council-control-icon" aria-hidden="true">✓</span>
              <span className="council-control-text"><b>Check local AI</b><small>Server, model and memory</small></span>
            </button>
          )}
        </CouncilControlTree> : agent.name}
        {canCheck && showCheck && <LocalCheck agent={agent} close={() => {
          setShowCheck(false);
          card.current?.querySelector<HTMLButtonElement>(".council-name-trigger")?.focus();
        }} />}
        <TransferMark state={transfer} />
        {exhausted && (
          <em className="agent-exhausted-tag" title="This AI has used all of its plan allowance. It sits out until its limit resets.">
            Exhausted
          </em>
        )}
        {localOffline && (
          <em className="agent-exhausted-tag agent-local-off-tag" title="This local model is switched off. It uses no memory or CPU and isn't asked until you turn it on.">
            Local Model Offline
          </em>
        )}
        {resetsAvailableLabel(agent.usage) ? (
          <span className="forecast-pill resets-available-pill" title="Usage resets granted to this account that haven't been used yet, as reported by its own CLI">
            {resetsAvailableLabel(agent.usage)}
          </span>
        ) : agent.id === "gpt" && forecast && forecast.chance_24h != null && (
          <span
            className="forecast-pill"
            title={`codex-reset.com forecast: ${forecast.chance_24h}% chance in 24h, ${forecast.chance_48h ?? "?"}% in 48h (${forecast.confidence ?? "low"} confidence)`}
            onClick={(e) => {
              e.stopPropagation();
              openUrl(FORECAST_SITE);
            }}
          >
            ~{forecast.chance_24h}% reset
          </span>
        )}
      </span>
      {/* Always present, at a fixed width, so the badge appearing or its digits changing
          can't resize the name column and re-wrap the card. */}
      <span
        className="agent-load"
        style={load !== undefined ? { color: pressureColor(load) } : { visibility: "hidden" }}
        title={load !== undefined ? `${agent.name}'s processes are using ${load}% of this PC (the busier of its CPU and memory share)` : undefined}
        aria-hidden={load === undefined}
      >
        {load !== undefined ? `▣ ${load}%` : ""}
      </span>
      {agent.local_power && !isWorking && !isFrozen ? (
        <span className="agent-state local-power-state">
          <LocalPowerButton agent={agent} conversation={conversation} onChanged={onPowerChanged ?? (() => {})} onError={onError ?? (() => {})} />
        </span>
      ) : isFrozen ? (
        <span className="agent-state" style={{ color: "var(--danger)" }} title="No output for a while; it may be stuck. Stop and resend if it doesn't recover.">Stalled</span>
      ) : isWorking ? (
        <span className="agent-state" style={{ color: "var(--accent)" }}>Working…</span>
      ) : state === "ready" ? (
        agent.update_available ? (
          <button
            className="link setup-link agent-update-link"
            onClick={() => onUpdate(agent)}
            title={`Open the matching ${agent.name} updater for ${agent.latest_version}; the terminal waits for your approval`}
          >
            Update · {agent.latest_version}
          </button>
        ) : (
          <span className="agent-state">{label}</span>
        )
      ) : state === "benched" ? (
        <span className="agent-state benched" title="It ran out of usage. The council carries on without it until its limit resets.">
          <span className="agent-reset" title={agent.reset_known && agent.benched_until ? `Out of usage · back ${resetTime(agent.benched_until)}` : "Out of usage"}>
            {agent.reset_known && agent.benched_until
              ? <>Out of usage · back {resetTime(agent.benched_until)}</>
              : <>Out of usage</>}
            {resetsAvailableLabel(agent.usage) ? (
              <span className="forecast-chance resets-available">{" "}· {resetsAvailableLabel(agent.usage)}</span>
            ) : agent.id === "gpt" && forecast && forecast.chance_24h != null && (
              <span className="forecast-chance" title={`codex-reset.com forecast: ${forecast.chance_24h}% chance in 24h, ${forecast.chance_48h ?? "?"}% in 48h`}>
                {" "}· {forecast.chance_24h}% reset chance
              </span>
            )}
          </span>
          <button className="link setup-link" onClick={() => onRetry(agent)} title="Ask it again now, without waiting for the reset">
            Retry
          </button>
        </span>
      ) : (
        <button className="link setup-link" onClick={() => onSetup(agent)} title={agent.hint}>
          {state === "missing" ? "Install" : "Sign in"}
        </button>
      )}
      {check && (
        <span className={`check ${check === "running" ? "check-running" : check.ok ? "check-ok" : "check-bad"}`} title={check === "running" ? "" : check.detail}>
          {check === "running"
            ? "testing…"
            : check.ok
              ? `✓ answered in ${(check.ms / 1000).toFixed(1)}s`
              : `✗ ${check.detail.split("\n")[0].slice(0, 90)}`}
        </span>
      )}
      <UsageMeter agent={agent} forecast={agent.id === "gpt" ? forecast : null} claudeResets={agent.id === "claude" ? claudeResets : null} />
      <span className="agent-kind" title={providerHint}>
        {agent.tool}
        {agent.model && <span className="model-tag" style={{ color: "#3b82f6" }}> · {agent.model}</span>}
        {agent.access !== "chat" && <span className="access-tag"> · {ACCESS_LEVELS.find((l) => l.id === agent.access)?.name}</span>}
      </span>
    </div>
  );
}

/** Green at 0%, through yellow, to red at 100%. */
function pressureColor(percent: number): string {
  const pct = Math.min(100, Math.max(0, percent));
  return `hsl(${Math.round(120 - (pct / 100) * 120)}, 85%, 50%)`;
}

function ordinal(n: number): string {
  return n === 2 ? "2nd" : n === 3 ? "3rd" : `${n}th`;
}

/** Live text may tighten the sidebar; only size or card/list changes expand it again. */
function useSidebarFit(ref: { current: HTMLElement | null }) {
  useLayoutEffect(() => {
    const el = ref.current;
    if (el) return observeSidebarFit(el);
  }, [ref]);
}

/** Rests the council list on the card for `id`; `layout` changes when the cards themselves do. */
function useCouncilFocus(ref: { current: HTMLElement | null }, id: string | null, glide: boolean, layout: string) {
  const follower = useRef<{ element: HTMLElement; follow: ReturnType<typeof followCouncilFocus> } | null>(null);
  useEffect(() => {
    const element = ref.current;
    if (follower.current?.element !== element) {
      follower.current?.follow.stop();
      follower.current = element ? { element, follow: followCouncilFocus(element) } : null;
    }
    follower.current?.follow.rest(id, glide);
  }, [ref, id, glide, layout]);
  useEffect(() => () => {
    follower.current?.follow.stop();
    follower.current = null;
  }, []);
}

function measureSlotContentHeight(slot: HTMLElement): number {
  const children = Array.from(slot.children);
  if (children.length === 0) return 0;
  const style = getComputedStyle(slot);
  const padY = (parseFloat(style.paddingTop) || 0) + (parseFloat(style.paddingBottom) || 0);
  let minTop = Infinity;
  let maxBottom = -Infinity;
  for (const child of children) {
    if (!(child instanceof HTMLElement)) continue;
    if (child.offsetHeight <= 0 && child.offsetWidth <= 0) continue;
    // Measure layout boxes rather than getBoundingClientRect() so mount transforms
    // like `@keyframes rise` (`translateY(4px)`) don't inflate the turn's height floor.
    const top = child.offsetParent === slot ? child.offsetTop : child.offsetTop - slot.offsetTop;
    const bottom = top + child.offsetHeight;
    if (top < minTop) minTop = top;
    if (bottom > maxBottom) maxBottom = bottom;
  }
  if (!Number.isFinite(minTop) || !Number.isFinite(maxBottom)) return 0;
  return Math.ceil(padY + Math.max(0, maxBottom - minTop));
}

/**
 * Holds the Explainability slot's peak height during an active turn (and across brief
 * round gaps) so activity updates and typed-text restarts don't bounce messages up and down.
 */
function useExplainabilitySlotStability(
  ref: { current: HTMLElement | null },
  active: boolean,
  conversation: string | null,
) {
  const floorRef = useRef<SlotFloorState>(createSlotFloorState());
  const settleTimerRef = useRef<number | undefined>(undefined);

  useLayoutEffect(() => {
    window.clearTimeout(settleTimerRef.current);
    settleTimerRef.current = undefined;
    floorRef.current = createSlotFloorState();
    if (ref.current) ref.current.style.minBlockSize = "";
  }, [ref, conversation]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const apply = () => {
      const next = nextSlotFloor(floorRef.current, {
        active,
        contentHeight: active ? measureSlotContentHeight(el) : 0,
        width: el.clientWidth,
      });
      floorRef.current = next;
      const target = slotMinBlockSize(next.floor);
      if (el.style.minBlockSize !== target) el.style.minBlockSize = target;
      if (next.floor === 0 && settleTimerRef.current !== undefined) {
        window.clearTimeout(settleTimerRef.current);
        settleTimerRef.current = undefined;
      }
    };

    if (active) {
      window.clearTimeout(settleTimerRef.current);
      settleTimerRef.current = undefined;
      apply();
    } else {
      apply();
      if (floorRef.current.floor > 0 && settleTimerRef.current === undefined) {
        settleTimerRef.current = window.setTimeout(() => {
          settleTimerRef.current = undefined;
          floorRef.current = { floor: 0, width: el.clientWidth };
          el.style.minBlockSize = "";
        }, EXPLAINABILITY_SETTLE_MS);
      }
    }

    return observeExplainabilitySlot(el, apply);
  }, [ref, active, conversation]);

  useEffect(() => () => {
    window.clearTimeout(settleTimerRef.current);
  }, []);
}

function gib(mb: number): string {
  return `${(mb / 1024).toFixed(1)} GiB`;
}

const ADAPTIVE_MODE_HELP: Record<SystemPressure["adaptive_mode"], string> = {
  eco: "Eco: effects paused, polling slowed and fewer AIs run at once, to keep this PC responsive.",
  balanced: "Balanced: normal effects and polling, with a moderate limit on AIs running at once.",
  full: "Full: every effect on and the most AIs at once, because this PC has room to spare.",
};

/** Minimal Wi-Fi strength bar inside the System Status box, under PC pressure: 0-100% link quality from signal strength, red to green. */
function WifiStrengthBar({ wifi }: { wifi: WifiStatus | null }) {
  if (!wifi) return null;
  const pct = wifi.connected ? Math.min(100, Math.max(0, Math.round(wifi.percent))) : 0;
  const color = wifiColor(pct);
  return (
    <div className="wifi-strength" role="meter" aria-label="Wi-Fi strength" aria-valuemin={0} aria-valuemax={100}
      aria-valuenow={pct} aria-valuetext={wifi.connected ? `${pct}%, ${wifiLabel(pct)}` : "No link"} title={wifiDetail(wifi)}>
      <div className="pc-pressure-header">
        <span className="pc-pressure-title">Wi-Fi</span>
        {wifi.connected
          ? <span className="pc-pressure-val" style={{ color }}>{pct}%</span>
          : <span className="pc-pressure-val muted">No link</span>}
      </div>
      <div className="pc-pressure-track">
        {wifi.connected && (
          <div className="pc-pressure-bar" style={{ width: `${pct}%`, backgroundColor: color, boxShadow: `0 0 6px ${color}` }} />
        )}
      </div>
    </div>
  );
}

/** Wi-Fi section of the System Status dialog: connection, link quality, signal and link rate. */
function WifiDetail({ wifi }: { wifi: WifiStatus | null }) {
  if (!wifi) return <p className="muted small">Wi-Fi status isn't available on this computer.</p>;
  if (!wifi.connected) return <p className="muted small">{wifi.recovery_detail || "Wi-Fi is off or not connected."}</p>;
  const pct = Math.min(100, Math.max(0, Math.round(wifi.percent)));
  const color = wifiColor(pct);
  return (
    <>
      <div className="pc-detail-meter">
        <div className="pc-detail-meter-head">
          <span>Link quality</span>
          <span style={{ color }}>{pct}% · {wifiLabel(pct)}</span>
        </div>
        <div className="pc-pressure-track">
          <div className="pc-pressure-bar" style={{ width: `${pct}%`, backgroundColor: color }} />
        </div>
      </div>
      <dl className="pc-detail-grid">
        <dt>Status</dt><dd style={{ color }}>Connected</dd>
        <dt>Signal</dt><dd>{typeof wifi.rssi_dbm === "number" ? `${wifi.rssi_dbm} dBm` : "not reported"}</dd>
        <dt>Link rate</dt><dd>{typeof wifi.link_mbps === "number" ? `${Math.round(wifi.link_mbps)} Mbps` : "not reported"}</dd>
      </dl>
      <p className="muted small">Link quality comes from signal strength: above about -50 dBm is excellent, below about -80 dBm is poor.</p>
    </>
  );
}

function EthernetRecoveryControl() {
  const [status, setStatus] = useState<Awaited<ReturnType<typeof api.ethernetRecoveryStatus>> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [adapterId, setAdapterId] = useState("");

  useEffect(() => {
    let mounted = true;
    void api.ethernetRecoveryStatus()
      .then((next) => { if (mounted) setStatus(next); })
      .catch(() => { /* Older backends do not expose the helper. */ });
    return () => { mounted = false; };
  }, []);

  if (!status?.supported) return null;
  const adapters = status.adapters ?? [];
  const canRemove = status.installed || status.needs_cleanup;
  const canInstall = adapters.some((adapter) => adapter.id === adapterId);
  const change = async () => {
    if (!canRemove && !canInstall) return;
    setBusy(true);
    setError("");
    try {
      setStatus(canRemove
        ? await api.ethernetRecoveryRemove()
        : await api.ethernetRecoveryInstall(adapterId));
    } catch (reason) {
      setError(String(reason));
      await api.ethernetRecoveryStatus().then(setStatus, () => {});
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="pc-detail-action">
      <p className="muted small" role="status">{error || status.detail}</p>
      {!canRemove && adapters.length > 0 && (
        <label>
          Ethernet adapter
          <select value={adapterId} onChange={(event) => setAdapterId(event.currentTarget.value)} disabled={busy}>
            <option value="">Choose an adapter</option>
            {adapters.map((adapter) => <option key={adapter.id} value={adapter.id}>{adapter.label}</option>)}
          </select>
        </label>
      )}
      <button type="button" className="secondary" disabled={busy || (!canRemove && !canInstall)} onClick={() => void change()}>
        {busy ? "Waiting for Windows…" : status.installed ? "Remove automatic recovery" : status.needs_cleanup ? "Clean up incomplete recovery" : "Allow automatic recovery once"}
      </button>
      {!canRemove && canInstall && <p className="muted small">Windows asks for administrator permission to enable the selected adapter automatically.</p>}
    </div>
  );
}

function EthernetDetail({ ethernet, recoveryDetail }: { ethernet: WifiStatus["ethernet"]; recoveryDetail?: string }) {
  if (!ethernet) return <><p className="muted small">Ethernet status isn’t available on this computer.</p><EthernetRecoveryControl /></>;
  if (!ethernet.connected) return <><p className="muted small">{recoveryDetail || "Ethernet isn’t connected."}</p><EthernetRecoveryControl /></>;
  const rate = ethernet.link_mbps;
  return (
    <>
      <dl className="pc-detail-grid">
        <dt>Status</dt><dd>Connected</dd>
        <dt>Link rate</dt><dd>{typeof rate === "number" && Number.isFinite(rate) && rate > 0 ? `${Math.round(rate)} Mbps` : "not reported"}</dd>
      </dl>
      <EthernetRecoveryControl />
    </>
  );
}

const HOVER_OPEN_DELAY_MS = 150;

/** Hover reveals the live readout without taking focus. Click or keyboard activation opens its dialog. */
function SystemStatusBox({ pressure, wifi, names, linkStatus }: { pressure: SystemPressure | null; wifi: WifiStatus | null; names: Record<string, string>; linkStatus: LinkStatus | null }) {
  const [open, setOpen] = useState(false);
  const [showProcesses, setShowProcesses] = useState(false);
  const [preview, setPreview] = useState<CSSProperties | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const processButton = useRef<HTMLButtonElement>(null);
  const restoreProcessFocus = useRef(false);
  const previewPanel = useRef<HTMLDivElement>(null);
  const leaveTimer = useRef<number | undefined>(undefined);
  const enterTimer = useRef<number | undefined>(undefined);
  const detailId = useId();
  const previewOpen = preview !== null;

  const keepPreview = () => window.clearTimeout(leaveTimer.current);
  const hidePreview = useCallback(() => {
    window.clearTimeout(leaveTimer.current);
    window.clearTimeout(enterTimer.current);
    setPreview(null);
  }, []);
  const leavePreview = () => {
    keepPreview();
    window.clearTimeout(enterTimer.current);
    // Leave enough time to cross the gap from the card to the floating readout.
    leaveTimer.current = window.setTimeout(hidePreview, 260);
  };
  const positionPreview = useCallback(() => {
    const rect = trigger.current?.getBoundingClientRect();
    if (!rect) return;
    const margin = 10;
    const gap = 8;
    const width = Math.min(360, Math.max(0, window.innerWidth - 2 * margin));
    const rightSide = rect.right + gap;
    const leftSide = rect.left - gap - width;
    const fitsRight = rightSide + width <= window.innerWidth - margin;
    const fitsLeft = leftSide >= margin;
    const beside = fitsRight || fitsLeft;
    const left = fitsRight ? rightSide : fitsLeft ? leftSide : Math.max(margin, Math.min(rect.left, window.innerWidth - width - margin));

    // If neither side fits, use the space below or above instead of covering the trigger.
    const top = Math.max(margin, beside ? rect.top : rect.bottom + gap);
    const bottom = Math.max(margin, window.innerHeight - (beside ? rect.bottom : rect.top - gap));
    const maxHeight = Math.min(560, window.innerHeight - Math.min(top, bottom) - margin);
    const verticalAnchor = top <= bottom ? { top } : { bottom };
    setPreview(maxHeight > 0 ? { left, width, maxHeight, ...verticalAnchor } : null);
  }, []);

  const close = useCallback(() => {
    restoreProcessFocus.current = false;
    setShowProcesses(false);
    setOpen(false);
    trigger.current?.focus();
  }, []);

  useLayoutEffect(() => {
    if (open && !showProcesses && restoreProcessFocus.current) {
      restoreProcessFocus.current = false;
      processButton.current?.focus();
    }
  }, [open, showProcesses]);

  useEffect(() => () => window.clearTimeout(leaveTimer.current), []);
  useLayoutEffect(() => {
    if (!previewOpen) return;
    const onScroll = (event: Event) => {
      if (event.target !== previewPanel.current) positionPreview();
    };
    window.addEventListener("resize", positionPreview);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      window.removeEventListener("resize", positionPreview);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [previewOpen, positionPreview]);

  useEffect(() => {
    if (!open && !previewOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (open) close();
      else hidePreview();
    };
    const onDown = (e: PointerEvent) => {
      const target = e.target;
      if (previewOpen && target instanceof Node && !trigger.current?.contains(target) && !previewPanel.current?.contains(target)) {
        hidePreview();
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown);
    };
  }, [open, previewOpen, close, hidePreview]);
  useEffect(() => () => {
    window.clearTimeout(leaveTimer.current);
    window.clearTimeout(enterTimer.current);
  }, []);
  if (!pressure && !wifi) return null;
  const pct = pressure ? Math.min(100, Math.max(0, pressure.percent)) : 0;
  const color = pressureColor(pct);
  const total = pressure?.total_memory_mb ?? 0;
  const available = pressure ? pressure.available_memory_mb ?? total * (1 - pressure.memory_percent / 100) : 0;
  const used = Math.max(0, total - available);
  const shares = Object.entries(pressure?.agents ?? {}).sort((a, b) => b[1] - a[1]);
  const shareSum = shares.reduce((sum, [, v]) => sum + v, 0);
  const meter = (label: string, value: number, detail: string) => {
    const v = Math.min(100, Math.max(0, value));
    return (
      <div className="pc-detail-meter">
        <div className="pc-detail-meter-head">
          <span>{label}</span>
          <span style={{ color: pressureColor(v) }}>{Math.round(v)}%</span>
        </div>
        <div className="pc-pressure-track">
          <div className="pc-pressure-bar" style={{ width: `${v}%`, backgroundColor: pressureColor(v) }} />
        </div>
        <div className="muted small">{detail}</div>
      </div>
    );
  };
  const details = (
    <>
      <h2 id={`${detailId}-title`}>System Status</h2>
      {pressure ? (
        <>
          <div className="section-label">
            PC pressure <span style={{ color }}>{pct}%</span>{" "}
            <span className="pc-detail-label" style={{ color }}>{pressure.label}</span>
          </div>
          <p className="muted small">The overall figure combines CPU and memory load.</p>
          {meter("CPU", pressure.cpu_percent, `${pressure.cores} logical core${pressure.cores === 1 ? "" : "s"}`)}
          {meter("Memory", pressure.memory_percent, `${gib(used)} used of ${gib(total)} · ${gib(available)} free`)}
        </>
      ) : (
        <p className="muted small">PC pressure isn't available yet.</p>
      )}
      <div className="section-label">Wi-Fi</div>
      <WifiDetail wifi={wifi} />
      <div className="section-label">Ethernet</div>
      <EthernetDetail ethernet={wifi?.ethernet} recoveryDetail={wifi?.ethernet_recovery_detail} />
      {pressure && (
        <>
          <div className="section-label">How Consilium is adapting</div>
          <dl className="pc-detail-grid">
            <dt>Hardware profile</dt><dd>{pressure.hardware_profile}</dd>
            <dt>Adaptive mode</dt><dd>{ADAPTIVE_MODE_HELP[pressure.adaptive_mode] ?? pressure.adaptive_mode}</dd>
            <dt>AIs at once</dt><dd>at most {pressure.recommended_parallel_agents}</dd>
          </dl>
          <div className="section-label">Share of this PC by AI</div>
          {shares.length ? (
            <dl className="pc-detail-grid">
              {shares.map(([id, v]) => (
                <Fragment key={id}>
                  <dt>{names[id] ?? id}</dt>
                  <dd style={{ color: pressureColor(v) }}>{v}%</dd>
                </Fragment>
              ))}
              <dt>All AIs together</dt><dd>{Math.round(shareSum)}%</dd>
            </dl>
          ) : (
            <p className="muted small">No AI process is running right now.</p>
          )}
        </>
      )}
    </>
  );
  return (
    <>
      <button
        ref={trigger}
        type="button"
        className="system-status"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open || previewOpen ? detailId : undefined}
        data-active={open || previewOpen ? "true" : undefined}
        aria-labelledby="system-status-title"
        onPointerEnter={(event) => {
          if (event.pointerType !== "mouse" || open) return;
          keepPreview();
          // A short hover delay keeps a pointer sweeping past the sidebar from flashing the readout.
          window.clearTimeout(enterTimer.current);
          enterTimer.current = window.setTimeout(positionPreview, HOVER_OPEN_DELAY_MS);
        }}
        onPointerLeave={(event) => {
          // No previewOpen guard: a fast flick can leave before React re-renders, and closing is harmless.
          if (event.pointerType === "mouse") leavePreview();
        }}
        onClick={() => { hidePreview(); setOpen(true); }}
      >
        <div id="system-status-title" className="system-status-title">System Status</div>
        {pressure && (
          <div className="pc-pressure">
            <div className="pc-pressure-header">
              <span className="pc-pressure-title">PC Pressure</span>
              <span className="pc-pressure-val" style={{ color }}>{pct}%</span>
            </div>
            <div className="pc-pressure-track">
              <div className="pc-pressure-bar" style={{ width: `${pct}%`, backgroundColor: color, boxShadow: `0 0 8px ${color}` }} />
            </div>
            <div className="pc-pressure-sub muted small">
              <span>CPU {pressure.cpu_percent}%</span>
              <span>RAM {pressure.memory_percent}%</span>
              <span className="pc-pressure-status" style={{ color }}>{pressure.label}</span>
            </div>
            <div className="pc-pressure-sub muted small">
              <span>Auto {pressure.adaptive_mode}</span>
              <span>max {pressure.recommended_parallel_agents} AI{pressure.recommended_parallel_agents === 1 ? "" : "s"}</span>
            </div>
          </div>
        )}
        <WifiStrengthBar wifi={wifi} />
      </button>
      {!open && preview && createPortal(
        <div
          ref={previewPanel}
          id={detailId}
          className="folder-panel pc-detail system-status-preview"
          role="region"
          aria-labelledby={`${detailId}-title`}
          style={preview}
          onPointerEnter={keepPreview}
          onPointerLeave={leavePreview}
        >
          {details}
        </div>,
        document.body,
      )}
      {open && createPortal(
        <div className="modal-backdrop" onClick={close}>
          <div id={detailId} className="modal pc-detail" role="dialog" aria-modal="true" aria-labelledby={`${detailId}-title`}
            data-processes={showProcesses ? "true" : undefined}
            onClick={(e) => e.stopPropagation()}>
            {showProcesses ? <ProcessInventoryView titleId={`${detailId}-title`} peers={linkStatus?.enabled ? linkStatus.peers : []} /> : <>{details}</>}
            <div className="confirm-actions">
              {showProcesses
                ? <button className="btn ghost" onClick={() => {
                  restoreProcessFocus.current = true;
                  setShowProcesses(false);
                }}>Back to System Status</button>
                : <button ref={processButton} className="btn ghost" onClick={() => setShowProcesses(true)}>Processes</button>}
              <button className="btn" onClick={close} autoFocus>Close</button>
            </div>
          </div>
        </div>,
        document.body,
      )}
    </>
  );
}

/** The value from the last render when this render's holds the same content (see same-content.mjs). */
function useSameContent<T>(value: T): T {
  const kept = useRef(value);
  kept.current = keepSame(kept.current, value);
  return kept.current;
}

/** A function whose identity never changes and which runs the newest `fn`, for handlers given to memoized rows. */
function useLatestCallback<A extends unknown[], R>(fn: (...args: A) => R): (...args: A) => R {
  const latest = useRef(fn);
  useLayoutEffect(() => { latest.current = fn; });
  return useCallback((...args: A) => latest.current(...args), []);
}

const NO_RECEIPTS: SeenReceipt[] = [];

/** One drawn entry of the transcript, with the read receipts, owner line and command handoffs that belong to it. */
type TranscriptRowProps = {
  e: ChatEvent;
  agents: AgentInfo[];
  current: string | null;
  cardArrivals: CardArrivals;
  transferArrivals: CardArrivals;
  cardReveal: boolean;
  cardWriting: boolean;
  netrunnerReveal: boolean;
  readyForArrival: () => boolean;
  /** This message's delete button was clicked once and waits for the confirming click. */
  armed: boolean;
  seen: SeenReceipt[];
  /** The AIs working on this message and waiting to; absent when no turn is running. */
  ownership?: { working: string[]; queued: string[] };
  transfers?: PowerShellTransferItem[];
  /** For a command's output report: the message whose command box it reports on. */
  original?: ChatEvent;
  answered: Map<string, RequestResolution>;
  decidingRequests: Set<string>;
  autoApprovalKeys: ReadonlySet<string>;
  autoApproves: boolean;
  commandActions: CommandActions;
  controlActions: ControlActions;
  decide: Decide;
  respondToRequest: Respond;
  replyTo: (e: ChatEvent) => void;
  deleteMessage: (e: ChatEvent) => void;
  bringIn: (a: AgentInfo) => void;
  setError: (message: string | null) => void;
};
/** Lists worked out again for every row on each new message; a row is drawn again only when its own changed. */
const TRANSCRIPT_ROW_LISTS = ["seen", "ownership", "transfers"] as const;

// A conversation draws a few hundred of these. Each is drawn again only when something it shows
// changed, not whenever the window around it does: a new message, a read receipt, a working
// indicator or a status poll used to redraw every message on screen, which is what stalled the
// arrival, typing and scrolling animations in a long or busy conversation.
const TranscriptRow = memo(function TranscriptRow({
  e, agents, current, cardArrivals, transferArrivals, cardReveal, cardWriting, netrunnerReveal, readyForArrival,
  armed, seen, ownership, transfers, original, answered, decidingRequests, autoApprovalKeys, autoApproves,
  commandActions, controlActions, decide, respondToRequest, replyTo, deleteMessage, bringIn, setError,
}: TranscriptRowProps) {
  return (
    <Fragment>
    <RevealOnArrival arrivals={cardArrivals} eventId={e.id} surface="message" enabled={cardReveal} readyToReveal={readyForArrival} activeDuration={netrunnerReveal ? NETRUNNER_REVEAL_ACTIVE_MS : undefined}>
      {(active, waiting) => e.kind === "message" ? (
        <article key={e.id} id={messageElementId(e.id)} className={`msg from-${e.sender}`} data-hud-node={e.sender.toUpperCase()}
          data-reveal="message" data-reveal-active={active ? "true" : undefined}
          data-reveal-waiting={waiting ? "true" : undefined}
          data-reveal-speaker={e.sender === "human" ? "human" : e.sender === "consilium" ? "system" : "ai"}>
          <CardReveal>
            <div className="msg-head">
              <span className="who">{senderName(e.sender, agents, e.via)}</span>
              {e.to.length > 0 && e.sender === "human" && (
                <span className="to">
                  {"→ "}
                  {e.to.map((t, idx) => (
                    <Fragment key={t}>
                      {idx > 0 && ", "}
                      <span className="to-target" style={{ color: participantColor(t, agents) }}>
                        {senderName(t, agents)}
                      </span>
                    </Fragment>
                  ))}
                </span>
              )}
              <span className="when">{time(e.ts)}</span>
              <button
                type="button"
                className="msg-reply"
                data-chat-hint={`Quote this message in the prompt box and address the reply to ${senderName(e.sender, agents, e.via)}.`}
                aria-label={`Reply to ${senderName(e.sender, agents, e.via)}`}
                onClick={() => replyTo(e)}
              >
                ↩
              </button>
              {e.sender === "human" && current && (
                <button
                  type="button"
                  className={`msg-delete${armed ? " armed" : ""}`}
                  data-chat-hint={armed
                    ? "Click again to delete. The AIs will disregard this message and drop the unfinished tasks it started."
                    : "Delete this message. The AIs will disregard it and drop the unfinished tasks it started."}
                  aria-label={armed ? "Confirm deleting this message" : "Delete this message"}
                  onClick={() => deleteMessage(e)}
                >
                  {armed ? "Delete?" : "🗑"}
                </button>
              )}
              {e.usage && e.usage.total_tokens > 0 && (
                <span
                  className="tokens-tag"
                  aria-label={e.usage.output_rate_milli !== undefined ? `Provider-reported completion rate: ${(e.usage.output_rate_milli / 1000).toFixed(1)} tokens per second` : undefined}
                  title={`Turn usage:\n• Total: ${num(e.usage.total_tokens)}\n• Input: ${num(e.usage.input_tokens)}\n• Output: ${num(e.usage.output_tokens)}${e.usage.thinking_tokens ? `\n• Thinking: ${num(e.usage.thinking_tokens)}` : ""}${e.usage.cache_read_tokens ? `\n• Cache read: ${num(e.usage.cache_read_tokens)}` : ""}`}
                >
                  {formatTokens(e.usage.total_tokens)} tokens
                  {e.usage.output_rate_milli !== undefined && ` · ${(e.usage.output_rate_milli / 1000).toFixed(1)} tok/s`}
                </span>
              )}
            </div>
            {e.attachments && e.attachments.length > 0 && (
              current && <ChatAttachments conversation={current} attachments={e.attachments} onError={setError} />
            )}
            <MessageBody event={e} agents={agents} answered={answered} deciding={decidingRequests} decide={e.sender === "human" ? undefined : decide} respond={e.sender === "human" ? undefined : respondToRequest} commands={commandActions} controls={controlActions} original={original} autoApprovalKeys={autoApprovalKeys} autoApproves={autoApproves} reveal={active} writing={active && cardWriting} netrunner={netrunnerReveal} />
            {e.sender === "human" && ownership && (
              <TaskOwnership ids={ownership.working} queued={ownership.queued} objective={taskObjective(e.text)} agents={agents} />
            )}
            <ClaimedTask event={e} agents={agents} />
            <SeenLine receipts={seen} agents={agents} />
            {e.add_ai?.filter((id) => agents.some((a) => a.id === id && !a.member)).map((id) => {
              const a = agents.find((x) => x.id === id)!;
              return (
                <div key={id} className="addai-suggest">
                  {senderName(e.sender, agents)} suggests adding <b>{a.name}</b> to the council.
                  <button title="Bring this AI into the council, installing it or opening its sign-in first if needed" className="btn primary small-btn" onClick={() => bringIn(a)}>
                    {agentState(a) === "ready" ? `Add ${a.name}` : agentState(a) === "missing" ? `Install ${a.name}` : `Sign in to ${a.name}`}
                  </button>
                </div>
              );
            })}
          </CardReveal>
        </article>
      ) : (
        <div key={e.id} className={`note note-${e.kind}`}
          data-reveal="message" data-reveal-active={active ? "true" : undefined}
          data-reveal-waiting={waiting ? "true" : undefined}
          data-reveal-speaker={e.kind === "system" || e.sender === "consilium" ? "system" : e.sender === "human" ? "human" : "ai"}>
          <CardReveal>
            {e.kind === "error" && e.sender !== "human" && /^\s*REQUEST:\s*\S/im.test(e.text) ? (
              <MessageBody event={e} agents={agents} answered={answered} deciding={decidingRequests} decide={decide} respond={respondToRequest} commands={commandActions} controls={controlActions} original={original} autoApprovalKeys={autoApprovalKeys} autoApproves={autoApproves} reveal={active} writing={active && cardWriting} netrunner={netrunnerReveal} />
            ) : <NoteBody text={e.sender === "consilium" && e.kind === "system" && e.text.includes("\nLinked AI switch outcome: ") ? e.text.split("\nLinked AI switch outcome: ", 1)[0] : e.text} agents={agents} writing={active && cardWriting} netrunner={netrunnerReveal} />}
          </CardReveal>
        </div>
      )}
    </RevealOnArrival>
    {transfers?.map(item => (
      <PowerShellTransfer key={item.key} item={item} arrivals={transferArrivals} motion={cardReveal}
        netrunner={netrunnerReveal} readyToReveal={readyForArrival} />
    ))}
    </Fragment>
  );
}, (previous, next) => sameProps(previous, next, TRANSCRIPT_ROW_LISTS));

// The prompt box keeps its own text so typing re-renders only this textarea, not the whole
// conversation (which made the caret lag in long chats). The app reads and sets it through a handle
// and only hears about empty <-> non-empty changes, for the Send button.
type DraftHandle = { get(): string; set(text: string): void; focus(): void };
const DraftBox = memo(
  forwardRef<DraftHandle, { initial: string; onEmptyChange: (empty: boolean) => void; onSend: () => void; onPasteFiles: (files: File[]) => void }>(
    function DraftBox({ initial, onEmptyChange, onSend, onPasteFiles }, ref) {
      const [text, setText] = useState(initial);
      const textRef = useRef(text);
      const area = useRef<HTMLTextAreaElement>(null);
      const update = (v: string) => {
        if (!v.trim() !== !textRef.current.trim()) onEmptyChange(!v.trim());
        textRef.current = v;
        setText(v);
      };
      useImperativeHandle(ref, () => ({
        get: () => textRef.current,
        set: update,
        focus: () => {
          const el = area.current;
          if (!el) return;
          el.focus();
          // Caret at the end, ready to type under the quote.
          requestAnimationFrame(() => el.setSelectionRange(el.value.length, el.value.length));
        },
      }));
      return (
        <textarea
          ref={area}
          value={text}
          onPaste={(e) => {
            const files = Array.from(e.clipboardData.files);
            if (files.length) {
              if (!e.clipboardData.getData("text")) e.preventDefault();
              onPasteFiles(files);
            }
          }}
          data-draft=""
          placeholder="Message the council…  (Enter to send, Shift+Enter for a new line; drop or paste files to attach)"
          onChange={(e) => update(e.target.value)}
          onKeyDown={(e) => {
            // Enter that finishes typing an accented or non-Latin character isn't a send.
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing && e.nativeEvent.keyCode !== 229) {
              e.preventDefault();
              // Holding Enter while adding a quick prompt must not send it on focus transfer.
              if (!e.repeat) onSend();
            }
          }}
          rows={3}
        />
      );
    },
  ),
);

const NO_CHAT_TO_ATTACH = "Couldn't attach: open a conversation first.";

function folderName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

// The AIs' last known status, shown the moment the window opens so the council doesn't start
// empty or "signed out" while the CLIs are asked again in the background.
const AGENTS_CACHE_KEY = "consilium.agents.v1";

function loadCachedAgents(): AgentInfo[] {
  try {
    const saved = JSON.parse(localStorage.getItem(AGENTS_CACHE_KEY) || "[]");
    return Array.isArray(saved) ? saved : [];
  } catch {
    return [];
  }
}

function saveCachedAgents(agents: AgentInfo[]) {
  try {
    localStorage.setItem(AGENTS_CACHE_KEY, JSON.stringify(agents));
  } catch {
    /* storage full or unavailable: the next start just checks from scratch */
  }
}

export default function App() {
  const [prefs, setPrefs] = useState<Prefs>(loadPrefs);
  const [meshPeers, setMeshPeers] = useState(0);
  const [linkStatus, setLinkStatus] = useState<LinkStatus | null>(null);
  const updateBackdrop = (change: Partial<BackdropPrefs>) =>
    setPrefs((current) => ({ ...current, backdrop: { ...current.backdrop, ...change } }));
  const cycleBackdrop = useCallback(() => setPrefs((current) => ({
    ...current, backdrop: { ...current.backdrop, mode: nextBackdrop(current.backdrop.mode) },
  })), []);
  useEffect(() => {
    if (!prefs.backdrop.enabled) return;
    const hotkey = (event: KeyboardEvent) => {
      if (!event.repeat && event.ctrlKey && event.shiftKey && !event.altKey && !event.metaKey && event.code === "KeyM") {
        event.preventDefault();
        cycleBackdrop();
      }
    };
    window.addEventListener("keydown", hotkey);
    return () => window.removeEventListener("keydown", hotkey);
  }, [prefs.backdrop.enabled, cycleBackdrop]);
  const [agents, setAgents] = useState<AgentInfo[]>(loadCachedAgents);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const conversationReads = useRef({ issued: 0, applied: 0, list: [] as Conversation[] });
  const [current, setCurrent] = useState<string | null>(null);
  const [events, setEvents] = useState<ChatEvent[]>([]);
  const eventsRef = useRef(events);
  eventsRef.current = events;
  const cardArrivals = useMemo(createCardArrivals, [current]);
  const cardArrivalsRef = useRef(cardArrivals);
  const pendingSentReveal = useRef<{ conversation: string; id: string; acceptedAt: number } | null>(null);
  // The chat draws only the events from this index on (transcript-window.mjs). A council that ran
  // for days has thousands of messages, and drawing them all made the window stop responding.
  const [storedWindowStart, setWindowStart] = useState(0);
  const [pendingSnapshotWindow, setPendingSnapshotWindow] = useState<string | null>(null);
  // Bound the first snapshot render before the effect persists its window.
  const windowStart = pendingSnapshotWindow === current
    ? initialStart(events.length)
    : storedWindowStart;
  const visibleEvents = useMemo(() => (windowStart > 0 ? events.slice(windowStart) : events), [events, windowStart]);
  const [turn, setTurn] = useState<TurnState | null>(null);
  const [activities, setActivities] = useState<Record<string, AgentActivity>>({});
  const draftBox = useRef<DraftHandle>(null);
  const [draftEmpty, setDraftEmpty] = useState(!(IN_APP ? RESUME?.draft ?? BACK?.draft ?? "" : demoDraft).trim());
  const setDraft = useCallback((text: string) => draftBox.current?.set(text), []);
  /** Text a card or a window offers for the message box: it never replaces what is there. */
  const offerDraft = useCallback((text: string) => setDraft(addBelow(draftBox.current?.get() ?? "", text)), [setDraft]);
  // The reply arrow on a message: addresses its sender (an AI on this computer) and quotes it in
  // the prompt box, keeping whatever was already typed below the quote.
  const replyTo = useCallback((e: ChatEvent) => {
    const box = draftBox.current;
    if (!box) return;
    const lines = e.text.trim().split(/\r?\n/).filter((l) => l.trim());
    let excerpt = lines.slice(0, 3).join("\n");
    if (excerpt.length > 240) excerpt = `${excerpt.slice(0, 240).trimEnd()}…`;
    else if (lines.length > 3) excerpt += " …";
    const quote = excerpt ? excerpt.split("\n").map((l) => `> ${l}`).join("\n") : "";
    const mention = e.sender !== "human" && !e.via ? `@${e.sender} ` : "";
    const existing = box.get().trim();
    box.set([quote, `${mention}${existing}`].filter(Boolean).join("\n"));
    box.focus();
  }, []);
  // Deleting one of your messages takes two clicks: the first arms the button for a few seconds.
  const [armedDelete, setArmedDelete] = useState<string | null>(null);
  useEffect(() => {
    if (!armedDelete) return;
    const timer = window.setTimeout(() => setArmedDelete(null), 4000);
    return () => window.clearTimeout(timer);
  }, [armedDelete]);
  /** Files waiting to go with the next message. */
  const [pending, setPending] = useState<Attachment[]>([]);
  const clipboardRead = useRef<symbol | null>(null);
  const [readingClipboard, setReadingClipboard] = useState(false);
  const [savingClipboard, setSavingClipboard] = useState(false);
  const discardClipboardRead = useCallback(() => {
    clipboardRead.current = null;
    setReadingClipboard(false);
    setSavingClipboard(false);
  }, []);
  const [dropping, setDropping] = useState(false);
  const [targets, setTargets] = useState<string[]>(["gpt", "claude"]);
  const [discuss, setDiscuss] = useState(!IN_APP);
  const [rounds, setRounds] = useState(3);
  const [persona, setPersonaState] = useState(loadPersona);
  const [auditOpen, setAuditOpen] = useState(false);
  const [repoOpen, setRepoOpen] = useState(false);
  const [branchesOpen, setBranchesOpen] = useState(false);
  const [wallpaper, setWallpaper] = useState<DailyWallpaper | null>(null);
  const [wallpaperRefresh, setWallpaperRefresh] = useState(0);
  /** Which Bing archive day is shown: 0 = today, up to 7 days back. */
  const [wallpaperIndex, setWallpaperIndex] = useState(0);
  /** The side preview card shown after Previous/Next, with the day it is waiting for. */
  const [wallpaperPeek, setWallpaperPeek] = useState<{ index: number; status: "loading" | "ready" | "failed" } | null>(null);
  const wallpaperPeekTimer = useRef<number | undefined>(undefined);
  const setPersona = (id: string) => {
    setPersonaState(id);
    savePersona(id);
  };
  const agentNames = useMemo(() => Object.fromEntries(agents.map((a) => [a.id, a.name])), [agents]);
  const [error, setError] = useState<string | null>(null);
  // Everything the window sends goes through this one: a second click joins the first, a failure
  // puts back what was taken, and it is shown (deliver.mjs).
  const [deliver] = useState(() => createDeliver(setError));
  const [showSettings, setShowSettings] = useState(!IN_APP && demoSettings);
  const [showLocalAiPreferences, setShowLocalAiPreferences] = useState(false);
  const [showRuleBooks, setShowRuleBooks] = useState(!IN_APP && demoRuleBooks);
  const localAiPreferencesTrigger = useRef<HTMLButtonElement>(null);
  const automationRevision = useRef(0);
  function savedAutomation(key: "auto_continue" | "auto_run_commands", on: boolean) {
    automationRevision.current += 1;
    setCouncil((c) => c ? { ...c, [key]: on } : c);
  }
  const localAiPreferencesRevision = useRef(0);
  const [showModules, setShowModules] = useState(false);
  const [showAgentRoster, setShowAgentRoster] = useState(false);
  const [harnesses, setHarnesses] = useState(() => withBuiltIns(readHarnesses()));
  const harnessRows = useRef<HTMLDivElement>(null);
  const previousHarnessCount = useRef(harnesses.length);
  useLayoutEffect(() => {
    const rows = harnessRows.current;
    if (rows && harnesses.length > previousHarnessCount.current) rows.scrollTop = rows.scrollHeight;
    previousHarnessCount.current = harnesses.length;
  }, [harnesses.length]);
  const [harnessPanel, setHarnessPanel] = useState<string | null>(null);
  const [harnessSaveError, setHarnessSaveError] = useState("");
  function saveHarnesses(next: Harness[]) {
    setHarnesses(next);
    try {
      localStorage.setItem(HARNESS_KEY, JSON.stringify(next.filter((h) => h.kind !== "builtin" || h.agent)));
      setHarnessSaveError("");
    } catch {
      setHarnessSaveError("Couldn’t save changes on this computer. They will last until this window reloads.");
    }
  }
  const [showFeatureRequest, setShowFeatureRequest] = useState(false);
  const [featureName, setFeatureName] = useState("");
  const [featureDescription, setFeatureDescription] = useState("");
  const [featureRequestError, setFeatureRequestError] = useState("");
  const [featureRequestBusy, setFeatureRequestBusy] = useState(false);
  const featureRequestTrigger = useRef<HTMLButtonElement>(null);
  const [quickSummonAvailable, setQuickSummonAvailable] = useState(false);
  const [addPanel, setAddPanel] = useState<"choose" | "ai" | "device" | "harness" | null>(!IN_APP && demoAddAi ? "ai" : null);
  const addTrigger = useRef<HTMLButtonElement>(null);
  const focusAddHeading = useCallback((heading: HTMLHeadingElement | null) => {
    heading?.focus({ preventScroll: true });
  }, []);
  function closeAddPanel() {
    setAddPanel(null);
    addTrigger.current?.focus();
  }
  const [showUsage, setShowUsage] = useState(false);
  const [replayChat, setReplayChat] = useState<string | null>(null);
  useEffect(() => { setReplayChat(null); }, [current]);
  const usageVisible = useRef(false);
  const usageRequest = useRef(0);
  const [budgetWarning, setBudgetWarning] = useState<{ id: string; text: string; message: string } | null>(null);
  const budgetCheck = useRef(false);
  const [showPalette, setShowPalette] = useState(false);
  const [showSearch, setShowSearch] = useState(false);
  const [showInbox, setShowInbox] = useState<boolean | InboxReview>(false);
  const inbox = useWaitingApprovals();
  const [showCatchUp, setShowCatchUp] = useState(false);
  const catchUp = useCatchUp();
  useEffect(() => {
    document.addEventListener("keydown", keepTabInDialog);
    return () => document.removeEventListener("keydown", keepTabInDialog);
  }, []);
  const [showMission, setShowMission] = useState(false);
  const mission = useMissions(current);
  const [showNight, setShowNight] = useState(false);
  const night = useNightShift();
  const waitingHere = inbox.waiting?.groups.find((group) => group.conversation === current)?.items.length ?? 0;
  // Voice chat: whether replies are being read aloud right now, and what the recogniser is hearing.
  const [speakingAgent, setSpeakingAgent] = useState<string | null>(null);
  const [speakingName, setSpeakingName] = useState<string | null>(null);
  const [speakQueue, setSpeakQueue] = useState<string[]>([]);
  const speaking = speakingAgent !== null;
  const [heard, setHeard] = useState("");
  const voiceRef = useRef(false);
  const agentsRef = useRef<AgentInfo[]>([]);
  const speakerRef = useRef<VoiceDirector | null>(null);
  if (!speakerRef.current) speakerRef.current = new VoiceDirector((playback) => {
    setSpeakingAgent(playback.current?.agent ?? null);
    setSpeakingName(playback.current?.name ?? null);
    setSpeakQueue(playback.queued.map((item) => item.agent));
  });
  const sendTextRef = useRef<(text: string) => void>(() => undefined);
  // Voice interrupting: a reply pauses when the human starts talking over it, and carries on
  // after RESUME_AFTER_MS if nothing more is said. Spoken "Consilium, …" commands run here.
  const [interrupting, setInterrupting] = useState(false);
  const resumeTimer = useRef<number | undefined>(undefined);
  const voiceCommandRef = useRef<(text: string) => boolean>(() => false);
  const [openAppAsk, setOpenAppAsk] = useState<string | null>(null);
  const [paletteQuery, setPaletteQuery] = useState("");
  const [paletteIndex, setPaletteIndex] = useState(0);
  const [turnStartTime, setTurnStartTime] = useState<number | null>(null);
  const [tokenReport, setTokenReport] = useState<TokenUsageReport | null>(null);
  const [usageLoading, setUsageLoading] = useState(false);
  const [checks, setChecks] = useState<Record<string, CheckResult | "running">>({});
  const [council, setCouncil] = useState<Council | null>(null);
  const [memoryText, setMemoryText] = useState("");
  const [memoryDirty, setMemoryDirty] = useState(false);
  const knownMembers = useRef<string[] | null>(null);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [repository, setRepository] = useState<string | null>(null);
  const [chooseRepository, setChooseRepository] = useState(false);
  const sourceRevision = useRef(0);
  useEffect(() => {
    if (!IN_APP) return;
    let active = true;
    const revision = sourceRevision.current;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let pending = false;
    const current = () => active && revision === sourceRevision.current;
    const loadSource = () => {
      if (pending || !current()) return;
      clearTimeout(retry);
      pending = true;
      api.getUpdateRepository().then((repo) => {
        if (!current()) return;
        window.removeEventListener("online", loadSource);
        setUpdateRepository(repo);
        setRepository(getUpdateRepository());
        if (retry) setUpdateNote("");
      }).catch((e) => {
        if (!current()) return;
        setUpdateNote(String(e));
        retry = setTimeout(loadSource, 5 * 60_000);
      }).finally(() => { pending = false; });
    };
    window.addEventListener("online", loadSource);
    loadSource();
    return () => {
      active = false;
      clearTimeout(retry);
      window.removeEventListener("online", loadSource);
    };
  }, []);
  const [updateNote, setUpdateNote] = useState<string>("");
  const [toast, setToast] = useState<string | null>(null);
  const [reconnectSync, setReconnectSync] = useState<Record<string, ReconnectSyncStatus>>({});
  const [agentsRefreshing, setAgentsRefreshing] = useState(false);
  const [decidingRequests, setDecidingRequests] = useState<Set<string>>(() => new Set());
  const [requestFloor, setRequestFloor] = useState<number | null>(null);
  const currentRef = useRef<string | null>(null);
  // Transcript reads per conversation, so a slower older read (the first load) can't overwrite
  // a newer one (the reload after the startup inbox replay) and bring back a deleted message.
  const transcriptReadsRef = useRef(new Map<string, { issued: number; applied: number }>());
  const beginTranscriptRead = useCallback((conversation: string) => {
    const reads = transcriptReadsRef.current;
    const record = reads.get(conversation) ?? { issued: 0, applied: 0 };
    reads.set(conversation, record);
    const generation = ++record.issued;
    // True when this read is the newest applied so far; it then becomes the floor.
    return () => {
      if (generation < record.applied) return false;
      record.applied = generation;
      return true;
    };
  }, []);
  /** Turn updates received for the open conversation, to tell a snapshot from a newer update. */
  const turnUpdatesRef = useRef(0);
  const agentRefreshRef = useRef<Promise<void> | null>(null);
  const usageRefreshRef = useRef<Promise<void> | null>(null);
  const [forecast, setForecast] = useState<ResetForecast | null>(null);
  const [claudeResets, setClaudeResets] = useState<ClaudeResetHistory | null>(null);
  const [pressure, setPressure] = useState<SystemPressure | null>(null);
  // Each pressure sample names a mode for that one moment; this is the steady answer the app
  // acts on, so a build that spikes the CPU does not switch every animation off and on.
  const [steady, setSteady] = useState(INITIAL_PERFORMANCE);
  const [wifi, setWifi] = useState<WifiStatus | null>(null);
  const [staged, setStaged] = useState<StagedUpdate | null>(null);
  const [downloadStatus, setDownloadStatus] = useState<UpdateDownloadStatus>({ active: false, version: "" });
  const [updating, setUpdating] = useState(false);
  const [switchBlade, setSwitchBlade] = useState<SwitchbladeStatus | null>(null);
  const [checkingSwitchBlade, setCheckingSwitchBlade] = useState(false);
  const [stagedUi, setStagedUi] = useState<{ version: string } | null>(null);
  const [requestingStatus, setRequestingStatus] = useState(false);
  const [requestingUpdate, setRequestingUpdate] = useState(false);
  const [downloadError, setDownloadError] = useState("");
  const [requestingInstallers, setRequestingInstallers] = useState(false);
  const [installerRequest, setInstallerRequest] = useState<{ message: string; url?: string } | null>(null);
  const [offlineUpdates, setOfflineUpdates] = useState<OfflineUpdateStatus | null>(null);

  function closeFeatureRequest() {
    if (featureRequestBusy) return;
    setShowFeatureRequest(false);
    setFeatureRequestError("");
    requestAnimationFrame(() => featureRequestTrigger.current?.focus());
  }

  async function submitFeatureRequest() {
    if (!current || !members.length) {
      setFeatureRequestError("Open a conversation with at least one AI first.");
      return;
    }
    let prompt: string;
    try {
      prompt = buildFeatureRequest(featureName, featureDescription);
    } catch (error) {
      setFeatureRequestError(String(error instanceof Error ? error.message : error));
      return;
    }
    const recipients = composerTargetIds(
      members.map((member) => member.id),
      [],
      false,
      members.filter(isExhausted).map((member) => member.id),
      members.filter(isLocalOffline).map((member) => member.id),
    );
    if (!recipients.length) {
      setFeatureRequestError("Every council member is out of usage or switched off. Try again after one becomes available.");
      return;
    }
    setFeatureRequestBusy(true);
    setFeatureRequestError("");
    ownSendRef.current = true;
    try {
      await api.send(current, prompt, recipients, 1);
      setShowFeatureRequest(false);
      setFeatureName("");
      setFeatureDescription("");
      setToast("Feature request sent to the council");
      setTimeout(() => setToast(null), 3500);
    } catch (error) {
      ownSendRef.current = false;
      setFeatureRequestError(`Couldn't send the feature request: ${error}`);
    } finally {
      setFeatureRequestBusy(false);
    }
  }

  async function buildInstallers() {
    setRequestingInstallers(true);
    setInstallerRequest(null);
    try {
      const url = await api.requestDraftInstallers();
      setInstallerRequest(url
        ? { message: "GitHub accepted the installer build request.", url }
        : { message: "GitHub accepted the workflow request. Open Installer builds to follow it." });
    } catch (error) {
      setInstallerRequest({ message: `Couldn't request installer builds: ${String(error)}` });
    } finally {
      setRequestingInstallers(false);
    }
  }
  // What the update emblem shows. A download this window started counts from the moment it is
  // requested until that request ends: the app's own report (`downloadStatus`, polled) lags a
  // little behind and also covers downloads started for a linked computer's update.
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [stagingVersion, setStagingVersion] = useState<string | null>(null);
  const updateChecks = useRef({ running: 0, since: 0, hide: 0 });
  const updateHooks = useMemo<UpdateCheckHooks>(() => ({
    onChecking: (active) => {
      const checks = updateChecks.current;
      window.clearTimeout(checks.hide);
      if (active) {
        if (checks.running++ === 0) checks.since = Date.now();
        setCheckingUpdate(true);
      } else if (--checks.running <= 0) {
        checks.running = 0;
        // GitHub usually answers within a moment: keep the emblem up long enough to be seen.
        checks.hide = window.setTimeout(() => setCheckingUpdate(false), Math.max(0, 1200 - (Date.now() - checks.since)));
      }
    },
    onDownloadStart: (version) => {
      setDownloadError("");
      setStagingVersion(version.replace(/^v/i, ""));
    },
    onDownloadEnd: () => setStagingVersion(null),
    onDownloadFailure: (error) => setDownloadError(`Couldn't prepare the GitHub update: ${String(error)}`),
  }), []);
  const downloadingUpdate = downloadStatus.active || stagingVersion !== null;
  const downloadingVersion = (downloadStatus.active && downloadStatus.version) || stagingVersion || "";
  const updatePhase: UpdatePhase | null = downloadingUpdate ? "downloading" : checkingUpdate ? "checking" : null;

  // Quick hover explanations for every control that has a title.
  useEffect(() => installHoverTips(), []);

  // Confirms this page started, so an instantly applied screen update isn't rolled back.
  useEffect(() => {
    api.uiLoaded()
      .then((version) => {
        if (!RESUME) return;
        clearResume(sessionStorage);
        setToast(`Screen updated${version ?? RESUME.version ? ` to ${version ?? RESUME.version}` : ""}, no restart needed`);
        setTimeout(() => setToast(null), 4000);
      })
      .catch(() => undefined);
  }, []);

  // A staged build is a file check, so checking it is cheap. Check every few
  // seconds, whenever the window comes back into view, and right after any new
  // message, so the button appears as soon as an AI reports the update is ready.
  const pollStaged = useCallback(() => {
    api.updateAvailable().then(setStaged).catch(() => undefined);
    api.uiUpdateAvailable().then(setStagedUi).catch(() => undefined);
    if (IN_APP) api.offlineUpdateStatus().then(setOfflineUpdates).catch(() => undefined);
    // A linked computer is installing an update: look for the release now, so this one follows.
    if (repository) api.releaseCheckRequested()
      .then((now) => (now ? checkForUpdate(true, updateHooks).then(setUpdate) : undefined))
      .catch(() => undefined);
  }, [repository, updateHooks]);
  useEffect(() => {
    pollStaged();
    const t = setInterval(pollStaged, 4000);
    const onShow = () => {
      if (document.visibilityState === "visible") pollStaged();
    };
    window.addEventListener("focus", pollStaged);
    document.addEventListener("visibilitychange", onShow);
    return () => {
      clearInterval(t);
      window.removeEventListener("focus", pollStaged);
      document.removeEventListener("visibilitychange", onShow);
    };
  }, [pollStaged]);

  useEffect(() => {
    const poll = () => api.updateDownloadStatus().then(setDownloadStatus).catch(() => undefined);
    const t = window.setInterval(poll, downloadingUpdate ? 500 : 4000);
    return () => window.clearInterval(t);
  }, [downloadingUpdate]);

  // SwitchBlade updates by itself, apart from Consilium, so its version can change while the app runs.
  const switchBladeActive = checkingSwitchBlade || (switchBlade !== null && switchBlade.state !== "idle");
  useEffect(() => {
    const poll = () => api.switchbladeStatus().then(setSwitchBlade).catch(() => undefined);
    poll();
    const t = window.setInterval(poll, switchBladeActive ? 1000 : 15_000);
    return () => window.clearInterval(t);
  }, [switchBladeActive]);
  const checkSwitchBlade = async () => {
    // Nothing is contacted before a repository is connected, so ask for one first.
    if (!repository) return checkNow();
    setCheckingSwitchBlade(true);
    try {
      setSwitchBlade(await api.checkSwitchbladeUpdate());
    } catch {
      // The status says why.
      await api.switchbladeStatus().then(setSwitchBlade).catch(() => undefined);
    } finally {
      setCheckingSwitchBlade(false);
    }
  };

  // Screen-only update: swap the page in place; the AIs' work carries on untouched.
  // The resume point is saved before the swap, so the new screen can reopen the same
  // conversation and draft; it's removed again if the swap fails.
  const autoApplySkipped = useRef<string | null>(null);
  const applyUi = async (automatic = false) => {
    const draft = draftBox.current?.get() ?? "";
    const version = stagedUi?.version ?? null;
    const saved = saveResume(sessionStorage, { conversation: currentRef.current, draft, version });
    const go = mayReload({ saved, draft, automatic });
    if (go === "no") {
      // Don't retry every second: wait for the human to apply this version by hand.
      autoApplySkipped.current = version ?? "";
      return;
    }
    if (go === "ask" && !confirm("Your unsent message couldn't be saved and will be lost when the screen reloads. Update anyway?")) return;
    setUpdating(true);
    try {
      await api.uiUpdateApply();
      window.location.reload();
    } catch (e) {
      clearResume(sessionStorage);
      setUpdating(false);
      alert(`Screen update failed: ${e}`);
    }
  };

  // Screen-only updates apply by themselves (Settings → Updates) once the human has paused for a
  // moment, with no dialog open and nothing half-typed outside the draft. The open conversation
  // and the draft come back after the reload.
  const lastActivity = useRef(Date.now());
  /** What the person would lose or be pulled away from right now (may-interrupt.mjs). */
  const heldWork = useRef(() => ({}) as Required<HeldWork>);
  heldWork.current = () => {
    const active = document.activeElement as HTMLElement | null;
    const editable = active && (active.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName));
    return {
      draft: draftBox.current?.get() ?? "",
      attachments: pending.length,
      sending: deliver.sending(),
      unsavedEdits: document.querySelectorAll(UNSAVED_EDIT).length,
      dialogOpen: Boolean(document.querySelector(OPEN_DIALOG)),
      editingOther: Boolean(editable && !active!.hasAttribute("data-draft")),
      capturing: voiceRef.current || Boolean(heard) || speakingAgent !== null,
    };
  };
  const autoApply = useRef<() => void>(() => undefined);
  autoApply.current = () => {
    const ready = readyToApply({
      ...heldWork.current(),
      enabled: prefs.autoApplyUi,
      staged: Boolean(stagedUi) && !staged,
      updating,
      reading: !followRef.current,
      idleMs: Date.now() - lastActivity.current,
    });
    if (!ready || autoApplySkipped.current === (stagedUi?.version ?? "")) return;
    void applyUi(true);
  };
  useEffect(() => {
    if (!IN_APP || !prefs.autoApplyUi || !stagedUi || staged) return;
    const touch = () => { lastActivity.current = Date.now(); };
    const events = ["keydown", "pointerdown", "pointermove", "wheel"] as const;
    events.forEach((e) => window.addEventListener(e, touch, { passive: true }));
    const t = window.setInterval(() => autoApply.current(), 1000);
    return () => {
      window.clearInterval(t);
      events.forEach((e) => window.removeEventListener(e, touch));
    };
  }, [prefs.autoApplyUi, stagedUi, staged]);

  const updateNow = async () => {
    setUpdating(true);
    try {
      await api.updateNow();
    } catch (e) {
      setUpdating(false);
      alert(`Update failed: ${e}`);
    }
  };
  const [cli, setCli] = useState<CliInstall | null>(null);
  // Follow new messages only while the human is at the bottom of the chat. Scrolling up to read
  // (or jumping to a request) pins the view until they scroll back down or press "New messages".
  const messagesRef = useRef<HTMLElement>(null);
  // Off-screen cards are not drawn; each keeps the height recorded here so the chat does not jump.
  const cardHeights = useRef<{ list: HTMLElement; stop: () => void } | null>(null);
  useEffect(() => {
    const list = messagesRef.current;
    if (cardHeights.current?.list === list) return;
    cardHeights.current?.stop();
    cardHeights.current = list ? { list, stop: rememberCardHeights(list) } : null;
  });
  // Forgetting the list here matters: React's strict mode runs this cleanup and then the effect
  // above again, and that effect starts recording only for a list it is not already holding.
  useEffect(() => () => {
    cardHeights.current?.stop();
    cardHeights.current = null;
  }, []);
  const thinkingSlotRef = useRef<HTMLDivElement>(null);
  const followRef = useRef(true);
  const followTarget = useRef<{ end: number; smooth: boolean; requestedAt: number } | null>(null);
  const followFrame = useRef(0);
  const stopFollow = useCallback(() => {
    if (followFrame.current) cancelAnimationFrame(followFrame.current);
    followFrame.current = 0;
  }, []);
  const followToEnd = useCallback((messages: HTMLElement, smooth: boolean, force = false) => {
    const end = Math.max(0, messages.scrollHeight - messages.clientHeight);
    // The arrival effect and layout observers share one glide, which follows the live bottom.
    // Native smooth scrolling can jump directly to its end after a stalled browser frame.
    if (smooth && followFrame.current) return;
    if (!force && smooth && followTarget.current?.smooth && followTarget.current.end === end && chatAtEnd(messages)) return;
    stopFollow();
    followTarget.current = { end, smooth, requestedAt: performance.now() };
    if (!smooth || Math.abs(end - messages.scrollTop) <= 4) {
      scrollChatToEnd(messages, chatScrollBehavior(false));
      return;
    }
    let previousFrame: number | null = null;
    const advance = (now: number) => {
      followFrame.current = 0;
      if (!followRef.current || messagesRef.current !== messages) return;
      const target = Math.max(0, messages.scrollHeight - messages.clientHeight);
      const frameMs = previousFrame === null ? 16 : now - previousFrame;
      previousFrame = now;
      const top = chatGlideStep(messages.scrollTop, target, frameMs);
      messages.scrollTo({ top, behavior: "auto" });
      if (followTarget.current) followTarget.current.end = target;
      if (top !== target) followFrame.current = requestAnimationFrame(advance);
    };
    followFrame.current = requestAnimationFrame(advance);
  }, [stopFollow]);
  const arrivalScrollSample = useRef<{ top: number; height: number; viewport: number; changedAt: number } | null>(null);
  const readyForArrival = useCallback(() => {
    const messages = messagesRef.current;
    if (!followRef.current || !messages) {
      arrivalScrollSample.current = null;
      return true;
    }
    const now = performance.now();
    const sample = arrivalScrollSample.current;
    const top = messages.scrollTop;
    const height = messages.scrollHeight;
    const viewport = messages.clientHeight;
    if (!sample || Math.abs(sample.top - top) > .5 || sample.height !== height || sample.viewport !== viewport) {
      arrivalScrollSample.current = { top, height, viewport, changedAt: now };
      return false;
    }
    // Keep the final viewport steady before starting the line, even if a worker's status
    // panel or an attachment changes height beside the transcript during the scroll.
    if (chatAtEnd(messages) && !followFrame.current) return now - sample.changedAt >= 80;
    if (!followFrame.current && now - sample.changedAt >= 180 && (!followTarget.current || now - followTarget.current.requestedAt >= 500)) {
      // A completed glide may have ended at an old target. Resume toward the
      // actual bottom instead of exposing the new card before it has reached its location.
      followToEnd(messages, true, true);
      sample.changedAt = now;
    }
    return false;
  }, [followToEnd]);
  const lastScrollTopRef = useRef(0);
  const smoothFollowUntilRef = useRef(0);
  const seenCountRef = useRef(0);
  // Set when the human sends from this window, so only their own new message pulls the chat down.
  // Command output, "Approved:" lines and messages from a linked computer are also sent as the
  // human, and used to snap the view to the bottom while they were reading further up.
  const ownSendRef = useRef(false);
  const [unseen, setUnseen] = useState(0);

  currentRef.current = current;
  cardArrivalsRef.current = cardArrivals;
  usageVisible.current = showUsage;

  const adaptiveMode = steady.mode;
  // What a window an AI made may read and do through the bridge (WindowBridge.tsx). It reads
  // the newest state each time it is asked, so one object serves for the app's whole life.
  const bridgeState = useRef({ agents, activities, pressure, current });
  bridgeState.current = { agents, activities, pressure, current };
  const windowBridge = useMemo<BridgeSources>(() => ({
    tasks: async () => {
      const now = bridgeState.current;
      return now.current ? tasksForWindow(await api.tasksGet(now.current), (id) => senderName(id, now.agents)) : [];
    },
    ais: () => aisForWindow(bridgeState.current.agents, bridgeState.current.activities, bridgeState.current.current),
    running: () => runningForWindow(liveProgress.getSnapshot(), Date.now(), estimateProgress),
    computer: () => computerForWindow(bridgeState.current.pressure),
    applyTask: async (op) => {
      const conversation = bridgeState.current.current;
      if (!conversation) throw new Error("No conversation is open.");
      await api.tasksApply(conversation, op);
    },
    say: (text) => {
      offerDraft(text);
      draftBox.current?.focus();
    },
  }), [offerDraft]);
  const [reducedMotion, setReducedMotion] = useState(() => typeof window !== "undefined"
    && Boolean(window.matchMedia?.("(prefers-reduced-motion: reduce)").matches));
  useEffect(() => {
    const motion = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    const update = (event: MediaQueryListEvent) => setReducedMotion(event.matches);
    motion?.addEventListener("change", update);
    return () => motion?.removeEventListener("change", update);
  }, []);
  const smoothChatMotion = chatMotionEnabled(prefs.effects, steady.still, reducedMotion);
  useLayoutEffect(() => {
    if (!smoothChatMotion && followRef.current && messagesRef.current) {
      followToEnd(messagesRef.current, false);
    }
    // A conversation change or disabled motion must cancel its pending animation frame.
    return stopFollow;
  }, [current, smoothChatMotion, followToEnd, stopFollow]);
  const cardReveal = smoothChatMotion;
  const netrunnerReveal = prefs.theme === "netrunner";
  const cardWriting = cardReveal && (prefs.theme === "netrunner" || prefs.theme === "retro84");

  useEffect(() => {
    let mounted = true;
    const poll = async () => {
      try {
        const p = await api.systemPressure();
        if (!mounted) return;
        setPressure(p);
        setSteady((state) => nextPerformance(state, p, Date.now()));
      } catch {
        // ignore
      }
    };
    poll();
    const interval = setInterval(poll, adaptiveMode === "eco" ? 5000 : adaptiveMode === "full" ? 2000 : 3000);
    return () => {
      mounted = false;
      clearInterval(interval);
    };
  }, [adaptiveMode]);

  useEffect(() => {
    let mounted = true;
    const poll = async () => {
      if (document.hidden) return;
      try {
        const w = await api.wifiStatus();
        if (mounted) setWifi(w);
      } catch {
        // Older backends have no Wi-Fi probe; leave the bar hidden.
      }
    };
    poll();
    const interval = setInterval(poll, adaptiveMode === "eco" ? 10000 : 5000);
    return () => {
      mounted = false;
      clearInterval(interval);
    };
  }, [adaptiveMode]);

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = prefs.theme;
    document.documentElement.dataset.effects = prefs.effects ? "on" : "off";
  }, [prefs.theme, prefs.effects]);

  useEffect(() => {
    savePrefs(prefs);
  }, [prefs]);

  useEffect(() => {
    document.documentElement.dataset.performance = adaptiveMode;
    document.documentElement.dataset.motion = steady.still ? "still" : "live";
  }, [adaptiveMode, steady.still]);

  useEffect(() => {
    if (!prefs.bingWallpaper) {
      setWallpaper(null);
      setWallpaperPeek(null);
      return;
    }
    return watchWallpaper(() => api.getDailyWallpaper(wallpaperIndex), (next) => {
      setWallpaper((current) => keepWallpaper(current, next));
      setWallpaperPeek((peek) => peek && peek.index === wallpaperIndex
        ? { ...peek, status: next && !next.fallback ? "ready" : "failed" } : peek);
    });
  }, [prefs.bingWallpaper, wallpaperRefresh, wallpaperIndex]);

  /** Previous/Next in Settings: load the neighbouring archive day and show it in the side card. */
  const stepWallpaper = (direction: "prev" | "next") => {
    const index = stepWallpaperIndex(wallpaperIndex, direction);
    if (index === wallpaperIndex) return;
    window.clearTimeout(wallpaperPeekTimer.current);
    setWallpaperIndex(index);
    setWallpaperPeek({ index, status: "loading" });
  };

  // The side card closes by itself a few seconds after its picture has loaded (or failed).
  useEffect(() => {
    if (!wallpaperPeek || wallpaperPeek.status === "loading") return;
    wallpaperPeekTimer.current = window.setTimeout(() => setWallpaperPeek(null), 5000);
    return () => window.clearTimeout(wallpaperPeekTimer.current);
  }, [wallpaperPeek]);

  /** Shows who is answering in `id` and what each AI is doing, as the app knows it now. Turn and
   *  activity updates are sent once, when they happen: a window that was still loading (after a
   *  restart the resumed turn starts first) or was showing another conversation missed them, and
   *  every council box looked idle while the AIs worked. An update that arrives while this
   *  snapshot is on its way is newer, so the snapshot is dropped. */
  const restoreTurn = useCallback((id: string) => {
    const updatesBefore = turnUpdatesRef.current;
    api.liveTurn(id)
      .then((live) => {
        if (!live || currentRef.current !== id || turnUpdatesRef.current !== updatesBefore) return;
        setTurn(live.turn);
        const started = live.activities.map((a) => a.started_at).filter((t) => t > 0);
        setTurnStartTime((prev) => (started.length ? Math.min(...started) : prev ?? Date.now()));
        // Activity that arrived meanwhile is newer than the snapshot's.
        setActivities((previous) => mergeActivitySnapshot(id, previous, live.activities));
      })
      .catch(() => undefined);
  }, []);

  const refreshAgents = useCallback(() => {
    // Focus, turn completion and the refresh button can all fire together. Share one request so
    // the provider CLIs are never probed more than once at a time, and update both snapshots as a
    // pair so access labels and council membership cannot briefly disagree.
    if (agentRefreshRef.current) return agentRefreshRef.current;
    setAgentsRefreshing(true);
    const localAiRevision = localAiPreferencesRevision.current;
    const automationAtStart = automationRevision.current;
    const request = Promise.all([api.agents(), api.getCouncil()])
      .then(([nextAgents, nextCouncil]) => {
        // Keep the last known usage on screen until the fresh reading arrives.
        setAgents((prev) => {
          const next = nextAgents.map((a) => {
            const old = prev.find((p) => p.id === a.id);
            // A check that couldn't answer (signed_in null: the CLI was slow or the keychain busy)
            // isn't a sign-out. Keep the last confirmed sign-in instead of asking to sign in again.
            const keep = a.path && a.signed_in == null && old?.signed_in === true;
            return {
              ...a,
              ...(keep ? { signed_in: true, available: true, hint: "" } : {}),
              usage: old?.usage ?? null,
            };
          });
          saveCachedAgents(next);
          // A refresh that found nothing new keeps the list the drawn messages already hold.
          return keepSame(prev, next);
        });
        setCouncil((current) => {
          const fresh = preserveSettings(nextCouncil, current, automationAtStart, automationRevision.current);
          if (!current || localAiPreferencesRevision.current === localAiRevision) return fresh;
          // A provider refresh can outlast a local preference save. Keep the newer preference.
          return {
            ...fresh,
            local_ai_favorite: current.local_ai_favorite,
            local_ai_fallback_order: current.local_ai_fallback_order,
            auto_local_backup: current.auto_local_backup,
            local_backup_min_free_ram_mb: current.local_backup_min_free_ram_mb,
            local_backup_cloud_below_percent: current.local_backup_cloud_below_percent,
          };
        });
        // Usage probes take several seconds; they update the meters when done without holding up
        // sign-in state or the refresh spinner.
        if (usageRefreshRef.current) return;
        const usageRequest = api
          .usage()
          .then((byId) => setAgents((prev) => keepSame(prev, prev.map((a) => ({ ...a, usage: byId[a.id] ?? null })))))
          .then(() => api.resetForecast())
          .then((f) => setForecast(f ?? null))
          .then(() => api.claudeResetHistory())
          .then((r) => setClaudeResets(r ?? null))
          .catch(() => undefined)
          .finally(() => {
            if (usageRefreshRef.current === usageRequest) usageRefreshRef.current = null;
          });
        usageRefreshRef.current = usageRequest;
      })
      .catch((e) => setError(`Couldn't refresh the council: ${e}`))
      .finally(() => {
        agentRefreshRef.current = null;
        setAgentsRefreshing(false);
      });
    agentRefreshRef.current = request;
    return request;
  }, []);

  const refreshAgentsAfterPower = useCallback(async () => {
    // The "turning on" note can start a status read that captures the model while it is
    // starting. Once the on/off request settles, let that read finish and obtain a new
    // snapshot. Coalescing with the old read can leave the card stuck at "Starting…".
    const inFlight = agentRefreshRef.current;
    if (inFlight) await inFlight;
    await refreshAgents();
  }, [refreshAgents]);

  const agentReadyScheduler = useRef<ReturnType<typeof createAgentReadyScheduler> | null>(null);
  useEffect(() => {
    let disposed = false;
    const scheduler = createAgentReadyScheduler(async () => {
      // A focus/turn refresh may have started just before the reset. Let it finish, including its
      // usage probe, then make one genuinely post-reset request instead of coalescing into it.
      const statusInFlight = agentRefreshRef.current;
      if (statusInFlight) await statusInFlight.catch(() => undefined);
      const usageInFlight = usageRefreshRef.current;
      if (usageInFlight) await usageInFlight.catch(() => undefined);
      if (disposed) return;
      await refreshAgents();
      const refreshedUsage = usageRefreshRef.current;
      if (refreshedUsage) await refreshedUsage.catch(() => undefined);
    });
    agentReadyScheduler.current = scheduler;
    scheduler.update(agentsRef.current);
    return () => {
      disposed = true;
      scheduler.stop();
      if (agentReadyScheduler.current === scheduler) agentReadyScheduler.current = null;
    };
  }, [refreshAgents]);
  useEffect(() => {
    agentReadyScheduler.current?.update(agents);
  }, [agents]);

  const refreshList = useCallback(async () => {
    const reads = conversationReads.current;
    const request = ++reads.issued;
    const list = await api.list();
    if (request < reads.applied) return reads.list;
    reads.applied = request;
    reads.list = list;
    setConversations(list);
    return list;
  }, []);

  const loadTokenUsage = useCallback(async (convId?: string | null) => {
    const id = convId ?? currentRef.current;
    const request = ++usageRequest.current;
    if (!id) {
      setTokenReport(null);
      setUsageLoading(false);
      return;
    }
    setUsageLoading(true);
    try {
      const dayStart = new Date().setHours(0, 0, 0, 0);
      const report = await api.tokenUsage(id, dayStart);
      if (request === usageRequest.current && id === currentRef.current) setTokenReport(report);
    } catch {
      if (request === usageRequest.current) setTokenReport(null);
    } finally {
      if (request === usageRequest.current) setUsageLoading(false);
    }
  }, []);

  const openUsage = useCallback(() => {
    setShowUsage(true);
  }, []);

  // Startup: agents, conversations (creating a first one), live events, update check.
  useEffect(() => {
    let disposed = false;
    let readingForEvent = false;
    let queuedRead = false;
    async function refreshAfterEvent() {
      if (disposed) return;
      queuedRead = true;
      if (readingForEvent) return;
      readingForEvent = true;
      try {
        do {
          queuedRead = false;
          await refreshList().catch(() => undefined);
        } while (queuedRead && !disposed);
      } finally {
        readingForEvent = false;
      }
    }

    refreshAgents();
    refreshList().then(async (list) => {
      void azureSpeechRegion();
      if (IN_APP) void refreshVoicePacks().catch(() => undefined);
      // After a screen update, reopen the conversation the human had open.
      const first = list.find((c) => c.id === (RESUME?.conversation ?? BACK?.conversation)) ?? list[0] ?? (await api.create());
      if (!list.length) await refreshList();
      setCurrent(first.id);
    }).catch((e) => setError(`Couldn't load your conversations: ${e}. Sending a message will try again.`));
    // Open-chat re-reads after the startup inbox replay. Events that arrive while one is
    // reading (an attachment repair keeps its sequence number) are kept and merged over the
    // snapshot, so the disk read can't hide them; a deletion during the read removes them.
    const replayReads = new Set<{ conversation: string; received: Map<string, ChatEvent>; deleted: Set<string> }>();
    const noteDuringReplayRead = (event: ChatEvent) => {
      for (const read of replayReads) {
        if (read.conversation === event.conversation) read.received.set(event.id, event);
      }
    };
    const reloadAfterReplay = (conversations: string[] | null) => {
      const open = currentRef.current;
      if (!open || !conversations?.includes(open)) return;
      const read = { conversation: open, received: new Map<string, ChatEvent>(), deleted: new Set<string>() };
      replayReads.add(read);
      const newest = beginTranscriptRead(open);
      api.load(open)
        .then((loaded) => {
          if (disposed || currentRef.current !== open || !newest()) return;
          cardArrivalsRef.current.remember(loaded);
          // The refreshed transcript is the baseline: live packets wait for the replay, so
          // anything newer on screen arrived during this read and is in `received`. An event
          // shown before and missing from disk now was deleted, even if its notice was missed.
          const received = [...read.received.values()];
          setEvents(mergeConversationEvents(orderConversationEvents(loaded), received)
            .filter((event) => !read.deleted.has(event.id)));
          // Draw only the newest part, as a normal load does; the replay may add thousands.
          setPendingSnapshotWindow(open);
        })
        .catch(() => undefined)
        .finally(() => replayReads.delete(read));
    };
    const un1 = onEvent((e) => {
      noteDuringReplayRead(e);
      if (e.conversation === currentRef.current) {
        if (e.kind !== "seen") cardArrivalsRef.current.arrive(e.id);
        setEvents((prev) => mergeConversationEvent(prev, e));
        // Full text stays in chat; an independent spoken briefing is relevance-gated and batched.
        if (voiceRef.current) {
          speakerRef.current?.sayEvent(e, senderName(e.sender, agentsRef.current));
        }
      }
      void refreshAfterEvent();
      // An AI saying an update is ready should light the button straight away.
      if (e.kind === "message" && e.sender !== "human") pollStaged();
      // A note from Consilium (an AI ran out of usage, or is back, or council on/off changed) changes the AIs' status.
      if (e.sender === "consilium") {
        if (e.kind === "system" && e.text.startsWith("Model fallback:")) {
          setToast(e.text);
          setTimeout(() => setToast((current) => current === e.text ? null : current), 8000);
        }
        refreshAgents();
        if (currentRef.current) api.switchedOff(currentRef.current).then(setOffHere).catch(() => setOffHere([]));
      }
    });
    const unSpecialistVoice = onSpecialistVoice((result) => {
      if (!disposed && result.conversation === currentRef.current && voiceRef.current) {
        speakerRef.current?.saySpecialist(result);
      }
    });
    const unHistory = Promise.all([
      onHistory((batch) => {
        batch.forEach(noteDuringReplayRead);
        const recovered = batch.filter((event) => event.conversation === currentRef.current);
        if (recovered.length) {
          cardArrivalsRef.current.receiveBatch(recovered);
          setEvents((previous) => mergeConversationEvents(previous, recovered));
        }
        void refreshAfterEvent();
      }),
      // A deletion from a linked computer leaves the open chat now, not on reopen.
      onRetracted((deleted) => {
        for (const read of replayReads) {
          if (read.conversation !== deleted.conversation) continue;
          read.received.delete(deleted.id);
          read.deleted.add(deleted.id);
        }
        if (deleted.conversation === currentRef.current) {
          setEvents((previous) => previous.filter((event) => event.id !== deleted.id));
        }
      }),
      // The startup inbox replay runs in the background and may file messages into the chat
      // that is already open. Re-read it from disk rather than merging an event batch, so a
      // message retracted during the replay stays gone.
      onInboxReplayed((conversations) => {
        void refreshAfterEvent();
        reloadAfterReplay(conversations);
      }),
    ]).then(([history, retracted, replayed]) => {
      // The replay may have finished before these listeners existed; ask once, now that a
      // later signal can't be missed. Re-reading twice is harmless.
      api.inboxReplayResult()
        .then((conversations) => {
          if (disposed || !conversations?.length) return;
          void refreshAfterEvent();
          reloadAfterReplay(conversations);
        })
        .catch(() => undefined);
      return () => { history(); retracted(); replayed(); };
    });
    const unCleared = onConversationsCleared((ids) => {
      if (disposed) return;
      setCurrent((open) => open && ids.includes(open) ? null : open);
      void refreshAfterEvent();
    });
    const un2 = onTurn((t) => {
      if (t.conversation === currentRef.current) {
        turnUpdatesRef.current += 1;
        setTurn(t.state === "running" ? t : null);
        if (t.state === "running") {
          setTurnStartTime((prev) => prev ?? Date.now());
        } else {
          setTurnStartTime(null);
          setActivities({});
        }
      }
      if (t.state === "idle") {
        refreshAgents();
        if (usageVisible.current) loadTokenUsage();
      }
    });
    const un3 = onActivity((activity) => {
      if (activity.conversation !== currentRef.current) return;
      setActivities((previous) => mergeActivitySnapshot(activity.conversation, previous, [activity]));
    });
    const un4 = onReconnectFocus(async (focus) => {
      const list = await refreshList().catch(() => [] as Conversation[]);
      const newest = list.find((conversation) => conversation.id === focus.conversation);
      if (disposed || !newest || currentRef.current === newest.id) return;
      // Opening another chat drops its attachments and unsaved workspace edits, so with anything
      // in hand the person is told and stays where they are.
      if (!mayInterrupt(heldWork.current())) {
        showReconnectToast(`Reconnected. The newest synced chat is “${newest.title}”.`, 6500);
        return;
      }
      setCurrent(newest.id);
      showReconnectToast("Reconnected and opened the newest synced chat.", 3500);
    });
    const lastReconnectSeen = new Map<string, number>();
    const showReconnectToast = (message: string, delay: number) => {
      setToast(message);
      window.setTimeout(() => {
        if (!disposed) setToast((current) => current === message ? null : current);
      }, delay);
    };
    const un5 = onReconnectSync((status) => {
      if (disposed) return;
      setReconnectSync((previous) => ({ ...previous, [status.node]: status }));
      if (status.phase === "syncing") {
        if (!shouldAnnounceReconnect(lastReconnectSeen, status.node, performance.now())) return;
        showReconnectToast(`${status.peer} reconnected.`, 3500);
        if (document.visibilityState !== "visible" && "Notification" in window && Notification.permission === "granted") {
          new Notification("Device reconnected", { body: `${status.peer} is syncing chats and tasks.` });
        }
      } else if (status.phase === "failed") {
        showReconnectToast(status.detail, 6500);
      }
      if (status.phase === "complete" || status.phase === "waiting") {
        window.setTimeout(() => {
          if (!disposed) setReconnectSync((previous) => expireReconnectStatus(previous, status));
        }, 5000);
      }
    });
    // Updates sent before these listeners were ready are gone, so ask once more what is running.
    void Promise.all([un2, un3]).then(() => {
      if (!disposed && currentRef.current) restoreTurn(currentRef.current);
    });
    // Coming back to the window (for example after signing in from the Setup terminal) re-checks
    // the AIs, at most once every 10 seconds.
    let lastCheck = Date.now();
    const onFocus = () => {
      if (Date.now() - lastCheck > 10_000) {
        lastCheck = Date.now();
        refreshAgents();
      }
    };
    window.addEventListener("focus", onFocus);
    return () => {
      disposed = true;
      un1.then((f) => f());
      unSpecialistVoice.then((f) => f(), () => undefined);
      unHistory.then((f) => f());
      unCleared.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
      un4.then((f) => f());
      un5.then((f) => f());
      window.removeEventListener("focus", onFocus);
    };
  }, [refreshAgents, refreshList, restoreTurn, beginTranscriptRead]);

  // Checks GitHub at launch and every 30 minutes (5 while a pushed version awaits its release); a newer release is downloaded and staged, and
  // with automatic install on (Settings → Updates) Consilium installs it and restarts by itself.
  useEffect(() => {
    if (!prefs.autoUpdate || !repository) return;
    let lastCheck = 0;
    let checking = false;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const check = (onStartup = false) => {
      if (checking || disposed) return;
      clearTimeout(timer);
      checking = true;
      lastCheck = Date.now();
      void checkForUpdate(false, updateHooks, onStartup)
        .then((result) => { if (!disposed) setUpdate(result); })
        .catch(() => undefined)
        .finally(() => {
          checking = false;
          if (!disposed) timer = setTimeout(check, nextUpdateCheckDelay());
        });
    };
    const onResume = () => {
      if (document.visibilityState === "visible" && Date.now() - lastCheck >= 30_000) check();
    };
    check(true);
    window.addEventListener("focus", onResume);
    window.addEventListener("online", onResume);
    document.addEventListener("visibilitychange", onResume);
    return () => {
      disposed = true;
      clearTimeout(timer);
      window.removeEventListener("focus", onResume);
      window.removeEventListener("online", onResume);
      document.removeEventListener("visibilitychange", onResume);
    };
  }, [prefs.autoUpdate, repository, updateHooks]);

  useEffect(() => {
    setPendingSnapshotWindow(null);
    setEvents([]);
    setTurn(null);
    setTurnStartTime(null);
    setActivities({});
    setRequestFloor(null);
    if (!current) return;
    let disposed = false;
    const newest = beginTranscriptRead(current);
    const show = (loaded: ChatEvent[]) => {
        if (disposed || currentRef.current !== current) return;
        loaded = orderConversationEvents(loaded);
        // A newer read (the replay reload) already applied: keep it, it honours deletions.
        if (newest()) {
          const sent = pendingSentReveal.current;
          if (sent?.conversation === current) {
            pendingSentReveal.current = null;
            if (Date.now() - sent.acceptedAt <= 2_000 && loaded.some((event) => event.id === sent.id)) {
              cardArrivals.arrive(sent.id);
            }
          }
          cardArrivals.remember(loaded);
          setEvents((previous) => mergeConversationEvents(loaded,
            previous.filter((event) => event.conversation === current)));
        }
        setPendingSnapshotWindow(current);
        setRequestFloor(initializeRequestFloor(current, loaded));
    };
    // The older messages of a conversation that opened with its newest ones. What is drawn stays.
    const addOlder = (older: ChatEvent[]) => {
      // A newer read of the whole conversation leaves nothing to add.
      if (!newest()) return;
      const before = eventsRef.current, after = mergeConversationEvents(older, before);
      const above = addedBefore(before, after);
      cardArrivals.remember(older);
      seenCountRef.current += after.length - before.length;
      setEvents((previous) => mergeConversationEvents(older, previous.filter((event) => event.conversation === current)));
      if (before.length) setWindowStart((start) => start + above);
      else setPendingSnapshotWindow(current);
    };
    openConversation(current, { first: show, rest: addOlder, wanted: () => !disposed && currentRef.current === current })
      .catch((e) => {
        if (!disposed && currentRef.current === current) setError(String(e));
      });
    restoreTurn(current);
    return () => { disposed = true; };
  }, [current, restoreTurn, beginTranscriptRead, cardArrivals]);

  useLayoutEffect(() => {
    if (!current || pendingSnapshotWindow !== current) return;
    setWindowStart(initialStart(events.length));
    setPendingSnapshotWindow(null);
  }, [current, events.length, pendingSnapshotWindow]);

  useEffect(() => {
    followRef.current = true;
    followTarget.current = null;
    arrivalScrollSample.current = null;
    seenCountRef.current = 0;
    ownSendRef.current = false;
    setUnseen(0);
    setAwayFromLatest(false);
  }, [current]);

  useLayoutEffect(() => {
    // Establish the motion window before ResizeObserver can see the newly reserved row.
    // Historical hydration has no fresh arrivals and must position itself without animation.
    const fresh = events.slice(Math.min(seenCountRef.current, events.length));
    if (smoothChatMotion && (followRef.current || ownSendRef.current) && fresh.some(event => cardArrivals.isFresh(event.id))) {
      smoothFollowUntilRef.current = performance.now() + SMOOTH_CHAT_FOLLOW_MS;
    }
  }, [events, smoothChatMotion, cardArrivals]);

  useEffect(() => {
    const fresh = events.slice(Math.min(seenCountRef.current, events.length));
    seenCountRef.current = events.length;
    // Read receipts aren't shown, so they neither count as new nor move the view.
    const shown = fresh.filter((e) => e.kind !== "seen").length;
    const mine = ownSendRef.current && fresh.some((e) => e.sender === "human" && e.kind === "message");
    if (mine) ownSendRef.current = false;
    if (followRef.current || mine) {
      followRef.current = true;
      setUnseen(0);
      // An update to an existing event may be streamed text. The resize observer follows that
      // growth; restarting native smooth scrolling on every chunk makes the chat feel springy.
      if (shown > 0 || mine) {
        const animate = smoothChatMotion && (mine || fresh.some(event => cardArrivals.isFresh(event.id)) || Boolean(messagesRef.current?.querySelector('[data-reveal-waiting="true"]')));
        smoothFollowUntilRef.current = animate ? performance.now() + SMOOTH_CHAT_FOLLOW_MS : 0;
        if (messagesRef.current) followToEnd(messagesRef.current, animate, mine);
      }
    } else if (shown > 0) {
      setUnseen((n) => n + shown);
    }
    // While following the newest message, the oldest drawn ones are dropped so the chat stays the
    // same size however long the council runs. A reader who scrolled up keeps what they see.
    setWindowStart((start) => advanceStart(start, events.length, followRef.current));
  }, [events, smoothChatMotion, cardArrivals, followToEnd]);

  // "Show earlier messages" draws more above the view. The view keeps its distance from the end
  // of the list, so the message being read stays where it was.
  const earlierAnchorRef = useRef<number | null>(null);
  function showEarlier() {
    const el = messagesRef.current;
    earlierAnchorRef.current = el ? el.scrollHeight - el.scrollTop : null;
    followRef.current = false;
    setWindowStart((start) => earlierStart(start));
  }
  useLayoutEffect(() => {
    const el = messagesRef.current;
    const fromEnd = earlierAnchorRef.current;
    earlierAnchorRef.current = null;
    if (!el || fromEnd === null) return;
    el.scrollTop = el.scrollHeight - fromEnd;
    lastScrollTopRef.current = el.scrollTop;
  }, [windowStart]);

  // Collapsed command boxes open while the mouse rests on them and close after it leaves; a
  // click keeps one open. Only real pointer movement counts (see hover-expand.mjs).
  useEffect(() => {
    const el = messagesRef.current;
    if (!el) return;
    const hover = createHoverExpand<HTMLDetailsElement>({
      isOpen: (box) => box.open,
      setOpen: (box, open) => {
        if (!box.isConnected) return;
        // The chat glides to keep its end in view while the box grows, as it does for a click.
        if (followRef.current && smoothChatMotion) smoothFollowUntilRef.current = performance.now() + SMOOTH_CHAT_FOLLOW_MS;
        box.open = open;
      },
      later: (run, ms) => window.setTimeout(run, ms),
      cancel: (timer) => window.clearTimeout(timer as number),
    });
    let lastX = NaN;
    let lastY = NaN;
    const onMove = (e: PointerEvent) => {
      // A scroll can report a "move" for a pointer that has not moved; touch has no hover.
      if (e.pointerType !== "mouse" || (e.screenX === lastX && e.screenY === lastY)) return;
      lastX = e.screenX;
      lastY = e.screenY;
      const box = e.target instanceof Element ? e.target.closest<HTMLDetailsElement>("details.command-disclosure") : null;
      hover.move(box && el.contains(box) ? box : null);
    };
    const onClick = (e: MouseEvent) => {
      const box = e.target instanceof Element ? e.target.closest("summary")?.parentElement : null;
      if (box instanceof HTMLDetailsElement && box.matches(".command-disclosure") && hover.click(box)) e.preventDefault();
    };
    document.addEventListener("pointermove", onMove, { passive: true });
    el.addEventListener("click", onClick);
    return () => {
      document.removeEventListener("pointermove", onMove);
      el.removeEventListener("click", onClick);
      hover.stop();
    };
  }, [current, smoothChatMotion]);

  // Shows the floating jump-to-latest button whenever the chat is scrolled off the bottom.
  const [awayFromLatest, setAwayFromLatest] = useState(false);

  // Only a scroll the reader started unpins; content shrinking, scroll anchoring and our own
  // scrolls also lower scrollTop and must not stop following.
  const userScrollIntentRef = useRef(0);
  useEffect(() => {
    const el = messagesRef.current;
    if (!el) return;
    const mark = () => { userScrollIntentRef.current = Date.now(); };
    const unpin = () => {
      mark();
      if (el.scrollHeight - el.clientHeight > 4) {
        followRef.current = false;
        followTarget.current = null;
        smoothFollowUntilRef.current = 0;
        stopFollow();
      }
    };
    // Upward wheel/trackpad and touch gestures express the reader's intent before WebKit
    // emits the corresponding scroll event, so they must interrupt the pending glide now.
    const onWheel = (e: WheelEvent) => { if (e.deltaY < 0) unpin(); };
    let touchY: number | null = null;
    const onTouchStart = (e: TouchEvent) => { touchY = e.touches.length === 1 ? e.touches[0].clientY : null; };
    const onTouchMove = (e: TouchEvent) => {
      mark();
      const y = e.touches.length === 1 ? e.touches[0].clientY : null;
      if (y !== null && touchY !== null && y > touchY + 2) unpin();
      touchY = y;
    };
    // Scrollbar drags hit the list itself; clicks on message controls (Collapse, Reply) hit children.
    const onPointer = (e: PointerEvent) => { if (e.target === el) mark(); };
    const onKey = (e: KeyboardEvent) => { if (["PageUp", "ArrowUp", "Home"].includes(e.key)) unpin(); };
    const onClick = (e: MouseEvent) => {
      if (!followRef.current || !smoothChatMotion || !(e.target instanceof Element)) return;
      if (e.target.closest("summary, [data-chat-expands]")) {
        smoothFollowUntilRef.current = performance.now() + SMOOTH_CHAT_FOLLOW_MS;
      }
    };
    el.addEventListener("wheel", onWheel, { passive: true });
    el.addEventListener("touchstart", onTouchStart, { passive: true });
    el.addEventListener("touchmove", onTouchMove, { passive: true });
    el.addEventListener("pointerdown", onPointer);
    el.addEventListener("keydown", onKey);
    el.addEventListener("click", onClick);
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("touchstart", onTouchStart);
      el.removeEventListener("touchmove", onTouchMove);
      el.removeEventListener("pointerdown", onPointer);
      el.removeEventListener("keydown", onKey);
      el.removeEventListener("click", onClick);
    };
  }, [current, smoothChatMotion, stopFollow]);

  function onMessagesScroll() {
    const el = messagesRef.current;
    if (!el) return;
    const top = el.scrollTop;
    const nearBottom = chatAtEnd(el);
    const readerIntent = Date.now() - userScrollIntentRef.current < 400;
    // Only an upward scroll unpins: smooth auto-scrolls and growing content never move scrollTop up.
    if (top < lastScrollTopRef.current - 2 && readerIntent) {
      followRef.current = false;
      followTarget.current = null;
      stopFollow();
    } else if (nearBottom && (!readerIntent || top > lastScrollTopRef.current + 2)) {
      followRef.current = true;
      setUnseen(0);
    }
    // The jump button shows whenever a reader is off the bottom, not only when far up. While the
    // chat is itself following to the newest message it is off the bottom for the length of the
    // glide; drawing the button then added and removed an entry of the list in mid-motion.
    setAwayFromLatest(jumpToLatestShown(nearBottom, followRef.current));
    lastScrollTopRef.current = top;
  }

  // Streamed text, images loading and expanded messages make the list taller without a new
  // event; while following, keep the newest content in view.
  useEffect(() => {
    const el = messagesRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    let frame = 0;
    const syncScroll = () => {
      if (!followRef.current) return;
      const glide = smoothChatMotion && (Boolean(followFrame.current) || performance.now() < smoothFollowUntilRef.current || Boolean(el.querySelector('[data-reveal-waiting="true"]')));
      followToEnd(el, glide);
      if (!glide) lastScrollTopRef.current = el.scrollTop;
    };
    const stick = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        syncScroll();
      });
    };
    // Sync immediately inside ResizeObserver (before paint) so Explainability height
    // changes don't leave a one-frame jump before scrollTop catches up.
    const ro = new ResizeObserver(syncScroll);
    ro.observe(el);
    Array.from(el.children).forEach((c) => ro.observe(c));
    const mo = new MutationObserver((records) => {
      for (const r of records) {
        r.addedNodes.forEach((n) => n instanceof Element && ro.observe(n));
        r.removedNodes.forEach((n) => n instanceof Element && ro.unobserve(n));
      }
      stick();
    });
    mo.observe(el, { childList: true });
    return () => {
      ro.disconnect();
      mo.disconnect();
      if (frame) cancelAnimationFrame(frame);
    };
  }, [current, smoothChatMotion, followToEnd]);

  function scrollToLatest() {
    followRef.current = true;
    setUnseen(0);
    if (smoothChatMotion) smoothFollowUntilRef.current = performance.now() + SMOOTH_CHAT_FOLLOW_MS;
    if (messagesRef.current) followToEnd(messagesRef.current, smoothChatMotion, true);
  }

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setShowPalette(false);
        setShowSearch((shown) => !shown);
      } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setShowSearch(false);
        setShowPalette((prev) => {
          if (!prev) {
            setPaletteQuery("");
            setPaletteIndex(0);
          }
          return !prev;
        });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    if (showUsage) loadTokenUsage(current);
  }, [showUsage, current, loadTokenUsage]);

  const meta = conversations.find((c) => c.id === current);
  const newLocalHarnessChat = meta?.mirrored_at != null;
  const projectWorkspace = useProjectWorkspace(current, events);
  const chosenRoot = meta?.workspace ?? council?.default_workspace ?? null;
  const [chatFolder, setChatFolder] = useState<{ id: string; path: string } | null>(null);
  const needsFolder = Boolean(meta && council && !chosenRoot);
  useEffect(() => {
    setChatFolder(null);
    if (!current || !needsFolder) return;
    let active = true;
    api.chatWorkFolder(current).then((path) => {
      if (active && path) setChatFolder({ id: current, path });
    }).catch((e) => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [current, needsFolder]);
  const projectWorkspaceRoot = chosenRoot ?? (chatFolder?.id === current ? chatFolder.path : null);
  const projectWorkspaceScopeRef = useRef({ conversation: current, root: projectWorkspaceRoot });
  projectWorkspaceScopeRef.current = { conversation: current, root: projectWorkspaceRoot };
  // The workspace is also the box for web pages and maps, which need no project folder.
  const projectWorkspaceVisible = Boolean(
    current && workspaceIsOpen(projectWorkspace.layout) && !projectWorkspace.layout.chatOnly,
  );
  const projectWorkspaceMounted = Boolean(
    current && workspaceIsOpen(projectWorkspace.layout),
  );
  const projectShellRef = useRef<HTMLDivElement>(null);
  const openProjectWorkspace = createProjectWorkspaceActions({
    conversation: current,
    root: projectWorkspaceRoot,
    update: projectWorkspace.update,
    onError: setError,
    isCurrent: (conversation, root) => {
      const scope = projectWorkspaceScopeRef.current;
      return scope.conversation === conversation && scope.root === root;
    },
  });
  const resizeProjectWorkspace = (clientX: number) => {
    const bounds = projectShellRef.current?.getBoundingClientRect();
    if (!bounds || bounds.width <= 0) return;
    // Chat sits to the left of the workspace, so its width runs from the shell's left edge.
    const chatPercent = Math.max(28, Math.min(72, ((clientX - bounds.left) / bounds.width) * 100));
    projectWorkspace.update((layout) => ({ ...layout, chatPercent }));
  };
  const beginProjectWorkspaceResize = (event: React.PointerEvent<HTMLDivElement>) => {
    event.preventDefault();
    const move = (next: PointerEvent) => resizeProjectWorkspace(next.clientX);
    const stop = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", stop);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", stop, { once: true });
  };
  const busy = turn?.state === "running" && turn.conversation === current;
  const { state: stopState, stop: stopChat } = useStopState(current, busy, events[events.length - 1]?.id);
  const runningMission = mission.missions.find((item) => item.state === "working");
  // Every AI answers at the same time, so several can be thinking at once.
  const thinkingIds = busy ? (turn?.agents?.length ? turn.agents : turn?.agent ? [turn.agent] : []) : [];
  const progressPeers = linkStatus?.enabled ? linkStatus.peers : [];
  const localProgress = getProgressEntries(current, turn, activities);
  const peerProgress = getPeerProgressEntries(current, progressPeers);
  const hasProgress = busy || peerProgress.length > 0;
  const hasReportedProgress = localProgress.some((entry) => entry.percent !== null)
    || peerProgress.some((entry) => entry.percent !== null);
  useExplainabilitySlotStability(thinkingSlotRef, hasProgress || hasReportedProgress, current);
  const activityLines = [
    ...localProgress.map(({ id, activity, task, percent }) => ({
      key: id,
      name: senderName(id, agents),
      nameColor: participantColor(id, agents),
      kind: activity?.kind ?? "thinking",
      at: activity?.updated_at,
      ...explainabilityRow(task, percent, activity, "Thinking"),
    })),
    ...peerProgress.map(({ id, node, computer, activity, task, percent }) => ({
      key: `${id}@${node}`,
      name: `${senderName(id, agents)} (${computer})`,
      nameColor: participantColor(id, agents),
      kind: activity?.kind ?? "working",
      at: activity?.updated_at,
      ...explainabilityRow(task, percent, activity, "Working"),
    })),
  ].map((activity) => ({ ...activity, group: activityColorGroup(activity.kind, activity.colorLabel) }));
  const leadActivityColor = activityLines[0]?.group.color;
  const seenByMessage = useMemo(() => receiptsByMessage(events), [events]);
  // Each working AI's line sits under the message it was handed, not under the newest message.
  const thinkingKey = thinkingIds.join(",");
  const ownershipByMessage = useMemo(
    () => taskOwnership(events, thinkingKey ? thinkingKey.split(",") : []),
    [events, thinkingKey],
  );
  const readyIds = useMemo(() => new Set(agents.filter((a) => a.available).map((a) => a.id)), [agents]);
  const configuredMembers = useMemo(() => agents.filter((a) => a.member), [agents]);
  const storage = useModelStorage(refreshAgentsAfterPower);
  const [localPins, setLocalPins] = useState<{ name: string; model: string }[]>([]);
  useEffect(() => {
    let active = true;
    api.pinnedLocalModels().then((pins) => {
      if (active && Array.isArray(pins)) setLocalPins(pins);
    }).catch(() => undefined);
    return () => { active = false; };
  }, []);
  const councilList = useMemo(() => councilGroups(configuredMembers, storage.archives), [configuredMembers, storage.archives]);
  const assignedSwitchBladePilot = harnesses.find((harness) => harness.kind === "builtin")?.agent;
  const switchBladePilots = useMemo(() => switchBladeLocalModels(agents, storage.archives, assignedSwitchBladePilot),
    [agents, storage.archives, assignedSwitchBladePilot]);
  const members = councilList.ordered;
  const regularArchives = councilList.archived.filter((item) => !item.blue_team && !item.red_team);
  const archivedLocalCount = regularArchives.length;
  const pinnedTag = (tag?: string) => tag?.toLowerCase().replace(/:latest$/, "");
  const pendingPins = localPins.filter((pin) =>
    !councilList.local.some((a) => pinnedTag(a.ollama_tag) === pinnedTag(pin.model))
    && !regularArchives.some((item) => pinnedTag(item.model) === pinnedTag(pin.model)));
  const scrollCouncil = councilList.ordered.length + archivedLocalCount + pendingPins.length >= 5;
  const localAiFavorite = council?.local_ai_favorite ?? null;
  const localAiOrder = council?.local_ai_fallback_order ?? [];
  const autoLocalBackup = council?.auto_local_backup ?? true;
  const localBackupMinFreeRamMb = council?.local_backup_min_free_ram_mb ?? 768;
  const localBackupCloudBelowPercent = council?.local_backup_cloud_below_percent ?? 0;
  const orderedLocalAis = orderLocalAis(councilList.local, localAiFavorite, localAiOrder);
  const localAiPositions = new Map(orderedLocalAis.map((agent, index) => [agent.id, index + 1]));

  async function saveLocalAiPreferences(
    favorite: string | null,
    order: string[],
    options?: { autoBackup?: boolean; minFreeRamMb?: number; cloudBelowPercent?: number },
  ) {
    const knownLocalAis = new Set(agents.filter((agent) => agent.local_model).map((agent) => agent.id));
    const next = await api.setLocalAiPreferences(
      favorite && knownLocalAis.has(favorite) ? favorite : null,
      order.filter((id) => knownLocalAis.has(id)),
      options,
    );
    localAiPreferencesRevision.current += 1;
    setCouncil((current) => current ? {
      ...current,
      local_ai_favorite: next.local_ai_favorite,
      local_ai_fallback_order: next.local_ai_fallback_order,
      auto_local_backup: next.auto_local_backup,
      local_backup_min_free_ram_mb: next.local_backup_min_free_ram_mb,
      local_backup_cloud_below_percent: next.local_backup_cloud_below_percent,
    } : next);
  }

  async function adoptLocalModel(model: string) {
    try {
      await api.adoptLocalModel(model);
    } finally {
      // A step that failed late may still have added the model, so what is shown is read again
      // either way.
      localAiPreferencesRevision.current += 1;
      refreshAgents();
      setCouncil(await api.getCouncil());
    }
  }

  function closeLocalAiPreferences() {
    setShowLocalAiPreferences(false);
    localAiPreferencesTrigger.current?.focus();
  }

  /** One small real task for a local AI, in a conversation and folder of its own. */
  async function startPracticeRun(agent: AgentInfo) {
    const fresh = await api.create();
    const practice = await api.practiceBegin(fresh.id, agent.id);
    await api.rename(fresh.id, `Practice run: ${agent.name}`);
    await api.setWorkspace(fresh.id, practice.folder);
    // Only the AI on trial answers: a hand-over then names no cloud AI and costs nothing.
    for (const other of members) {
      if (other.id !== agent.id) await api.setAiOn(fresh.id, other.id, false);
    }
    await api.setChatAutoRun(fresh.id, true);
    await refreshList();
    setCurrent(fresh.id);
    closeLocalAiPreferences();
    await api.send(fresh.id, practice.request, [agent.id], 1);
  }
  // AIs switched off in this conversation with the Start/Stop button in their council box.
  const [offHere, setOffHere] = useState<string[]>([]);
  useEffect(() => {
    if (!current) {
      setOffHere([]);
      return;
    }
    api.switchedOff(current).then(setOffHere).catch(() => setOffHere([]));
  }, [current]);
  async function toggleOn(id: string) {
    if (!current) return;
    try {
      setOffHere(await api.setAiOn(current, id, offHere.includes(id)));
    } catch (e) {
      setError(String(e));
    }
  }

  const [linkedSwitchSnapshot, setLinkedSwitchSnapshot] = useState<{ conversation: string; states: LinkedAiSwitchState[] } | null>(null);
  const linkedSwitches = linkedSwitchSnapshot?.conversation === current ? linkedSwitchSnapshot.states : [];
  const [switchingLinked, setSwitchingLinked] = useState<string | null>(null);
  useEffect(() => {
    if (!current || !linkStatus?.enabled) return;
    let disposed = false;
    const refresh = () => api.linkedAiSwitches(current).then((states) => {
      if (!disposed) setLinkedSwitchSnapshot((previous) => previous?.conversation === current
        && JSON.stringify(previous.states) === JSON.stringify(states) ? previous : { conversation: current, states });
    }).catch(() => undefined);
    void refresh();
    const timer = window.setInterval(refresh, 2000);
    return () => { disposed = true; window.clearInterval(timer); };
  }, [current, linkStatus?.enabled]);
  const observedLinked = useMemo(() => observedLinkedAgents(events), [events]);
  const linkedCouncil = useMemo(() => getLinkedCouncilEntries(current,
    linkStatus?.enabled ? linkStatus.peers : [], observedLinked, linkedSwitches),
  [current, observedLinked, linkStatus, linkedSwitches]);
  async function switchLinkedAi(node: string, agent: string, on: boolean) {
    if (!current) return;
    const conversation = current;
    setSwitchingLinked(`${node}/${agent}`);
    try {
      await api.setLinkedAiOn(conversation, node, agent, on);
    } catch (err) {
      setError(String(err));
    } finally {
      const states = await api.linkedAiSwitches(conversation).catch(() => null);
      if (states && currentRef.current === conversation) setLinkedSwitchSnapshot({ conversation, states });
      setSwitchingLinked(null);
    }
  }

  const [openModelPicker, setOpenModelPicker] = useState<string | null>(null);
  const [openAccessPicker, setOpenAccessPicker] = useState<string | null>(null);
  const [pickerAnchorRect, setPickerAnchorRect] = useState<DOMRect | null>(null);
  const [modelChoices, setModelChoices] = useState<Record<string, ModelChoice[]>>({});
  const [loadingModels, setLoadingModels] = useState<Record<string, boolean>>({});

  function toggleModelPicker(id: string, el: HTMLElement) {
    if (openModelPicker === id) {
      setOpenModelPicker(null);
      setPickerAnchorRect(null);
    } else {
      setOpenModelPicker(id);
      setOpenAccessPicker(null);
      setPickerAnchorRect(el.getBoundingClientRect());
      // Refresh after a CLI update, account change or a failed/empty catalog read.
      if (!loadingModels[id]) {
        setLoadingModels((prev) => ({ ...prev, [id]: true }));
        api.listModels(id)
          .then((choices) => setModelChoices((prev) => ({ ...prev, [id]: choices })))
          .catch((err) => setError(`Couldn't list models for ${id}: ${err}`))
          .finally(() => setLoadingModels((prev) => ({ ...prev, [id]: false })));
      }
    }
  }

  function toggleAccessPicker(id: string, el: HTMLElement) {
    if (openAccessPicker === id) {
      setOpenAccessPicker(null);
      setPickerAnchorRect(null);
    } else {
      setOpenAccessPicker(id);
      setOpenModelPicker(null);
      setPickerAnchorRect(el.getBoundingClientRect());
    }
  }

  async function handleSetModel(agentId: string, model: string | null) {
    try {
      await api.setModel(agentId, model);
      setOpenModelPicker(null);
      setPickerAnchorRect(null);
      refreshAgents();
    } catch (e) {
      setError(`Couldn't set model: ${e}`);
    }
  }

  useEffect(() => {
    if (!openModelPicker && !openAccessPicker) return;
    function handleClickOutside(e: MouseEvent) {
      const target = e.target as HTMLElement | null;
      if (target?.closest(".picker-popover") || target?.closest(".model-picker-btn") || target?.closest(".access-picker-btn")) {
        return;
      }
      setOpenModelPicker(null);
      setOpenAccessPicker(null);
      setPickerAnchorRect(null);
    }
    function handleKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setOpenModelPicker(null);
        setOpenAccessPicker(null);
        setPickerAnchorRect(null);
      }
    }
    function handleScrollOrResize(e: Event) {
      // A live Codex catalog can overflow the model menu; scrolling its choices must not close it.
      if (e.type === "scroll" && e.target instanceof Element && e.target.closest(".picker-popover")) return;
      setOpenModelPicker(null);
      setOpenAccessPicker(null);
      setPickerAnchorRect(null);
    }
    window.addEventListener("mousedown", handleClickOutside);
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", handleScrollOrResize);
    window.addEventListener("scroll", handleScrollOrResize, true);
    return () => {
      window.removeEventListener("mousedown", handleClickOutside);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", handleScrollOrResize);
      window.removeEventListener("scroll", handleScrollOrResize, true);
    };
  }, [openModelPicker, openAccessPicker]);

  // Everyone in the council is asked by default: after a restart, and when an AI joins.
  useEffect(() => {
    if (!agents.length) return;
    const ids = members.map((m) => m.id);
    const before = knownMembers.current;
    setTargets((t) => {
      if (before === null) return ids;
      const added = ids.filter((id) => !before.includes(id));
      return [...t.filter((id) => ids.includes(id)), ...added.filter((id) => !t.includes(id))];
    });
    knownMembers.current = ids;
  }, [agents, members]);

  // An AI that runs out of usage is switched off under Ask, and switched back on when its limit
  // resets, unless the human changed that chip themselves in the meantime.
  const autoOff = useRef<Set<string>>(new Set());
  const exhaustedKey = members.filter(isExhausted).map((m) => m.id).sort().join(",");
  useEffect(() => {
    const out = new Set(exhaustedKey ? exhaustedKey.split(",") : []);
    setTargets((t) => {
      let next = t;
      for (const id of out) {
        if (next.includes(id)) {
          next = next.filter((x) => x !== id);
          autoOff.current.add(id);
        }
      }
      for (const id of [...autoOff.current]) {
        if (out.has(id)) continue;
        autoOff.current.delete(id);
        if (members.some((m) => m.id === id) && !next.includes(id)) next = [...next, id];
      }
      return next;
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [exhaustedKey]);
  // A local model that is switched off in its council card must also be switched off under Ask.
  // Remember only selections removed by this effect, so turning the model back on restores its
  // chip without overriding a chip the human had already switched off themselves.
  const autoLocalOff = useRef<Set<string>>(new Set());
  const localOfflineIds = members.filter(isLocalOffline).map((member) => member.id);
  const localOfflineKey = localOfflineIds.slice().sort().join(",");
  const targetSelectionKey = targets.slice().sort().join(",");
  useEffect(() => {
    const offline = new Set(localOfflineKey ? localOfflineKey.split(",") : []);
    const selectedOffline = targets.filter((id) => offline.has(id));
    if (selectedOffline.length) {
      for (const id of selectedOffline) autoLocalOff.current.add(id);
      setTargets((selected) => selected.filter((id) => !offline.has(id)));
      return;
    }

    const memberIds = new Set(members.map((member) => member.id));
    const restore: string[] = [];
    for (const id of [...autoLocalOff.current]) {
      if (offline.has(id)) continue;
      autoLocalOff.current.delete(id);
      if (memberIds.has(id)) restore.push(id);
    }
    if (restore.length) {
      setTargets((selected) => [...selected, ...restore.filter((id) => !selected.includes(id))]);
    }
    // These keys capture the power and selection state; members is read from this render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [localOfflineKey, targetSelectionKey]);
  // Exclude offline local models even before their saved selection has been reconciled.
  const composerTargets = () => {
    const memberIds = members.map((member) => member.id);
    return {
      to: composerTargetIds(
        memberIds,
        targets,
        true,
        members.filter(isExhausted).map((member) => member.id),
        localOfflineIds,
      ),
      useLocalFallback: isFullCouncilSelection(memberIds, targets, autoOff.current, autoLocalOff.current),
    };
  };
  const composerRounds = () => composerRoundCount(prefs.showComposerTools, discuss, rounds);
  const others = useMemo(() => agents.filter((a) => !a.member), [agents]);

  // The backend broadcasts the sent message too. Merge its receipt in case it arrives first.
  function showSentMessage(event: ChatEvent) {
    if (!event?.id || event.sender !== "human" || event.kind !== "message") return;
    if (event.conversation !== currentRef.current) {
      if (!currentRef.current) pendingSentReveal.current = { conversation: event.conversation, id: event.id, acceptedAt: Date.now() };
      return;
    }
    cardArrivalsRef.current.arrive(event.id);
    setEvents((previous) => mergeConversationEvent(previous, event));
  }

  // Sending while the AIs are answering doesn't interrupt them: they read it and carry on. Stop interrupts.
  async function send(budgetChecked = false) {
    // Enter also calls send directly. Keep the image with this draft until the user can review it.
    if (clipboardRead.current || readingClipboard) return;
    const text = draftBox.current?.get() ?? "";
    if (budgetCheck.current || (!budgetChecked && budgetWarning) || (!text.trim() && !pending.length)) return;
    const limit = prefs.dailyTokenWarning;
    if (!budgetChecked && current && prefs.showComposerTools && discuss && !busy && Number.isSafeInteger(limit) && limit > 0) {
      budgetCheck.current = true;
      let message = "";
      try {
        const dayStart = new Date().setHours(0, 0, 0, 0);
        const report = await api.tokenUsage(current, dayStart);
        const total = Object.values(report.today).reduce((sum, agent) => sum + agent.total_tokens, 0);
        if (total >= limit) {
          message = `Consilium recorded ${num(total)} tokens today. Your warning threshold is ${num(limit)} tokens.`;
        }
      } catch {
        message = "Consilium couldn't check today's recorded token usage.";
      } finally {
        budgetCheck.current = false;
      }
      if (current !== currentRef.current || text !== (draftBox.current?.get() ?? "")) return;
      if (message) {
        setBudgetWarning({ id: current, text, message });
      } else {
        await sendRef.current(true);
      }
      return;
    }
    setError(null);
    // Taken before anything is waited for, so a second Enter finds an empty box.
    const files = pending;
    setDraft("");
    setPending([]);
    let id = current;
    // Attachments stay with the conversation they were made in.
    const filesFit = () => !files.length || id === currentRef.current;
    // If the app's engine doesn't answer, say so instead of leaving the box empty and silent.
    const slow = window.setTimeout(() => setError("Your message is taking unusually long to send. It will appear here once Consilium accepts it."), 15000);
    await deliver(async () => {
      // Enter used to do nothing at all when no conversation was open (for example when the list
      // failed to load at startup). Open the newest one, or start one, and send there instead.
      // A message sent while that is under way waits for the same conversation.
      id ??= await deliver.once("open-chat", async () => {
        try {
          const list = await refreshList();
          const opened = (list[0] ?? (await api.create())).id;
          setCurrent(opened);
          return opened;
        } catch (e) {
          throw new Error(`Couldn't send: no conversation is open, and opening one failed (${e}). Your message is still in the box.`);
        }
      });
      const { to, useLocalFallback } = composerTargets();
      ownSendRef.current = true;
      const message = await api.send(
        id, withPersona(text, prefs.showComposerTools ? persona : ""), to, composerRounds(), false, files, useLocalFallback,
      );
      showSentMessage(message);
      setError((e) => (e?.startsWith("Your message is taking") ? null : e));
    }, {
      back: () => {
        ownSendRef.current = false;
        setDraft(putBack(draftBox.current?.get() ?? "", text));
        if (filesFit()) setPending((since) => [...files, ...since]);
      },
      failed: (why) => filesFit() ? why : `${why.replace(/[.\s]+$/, "")}. Your message is back in the box. Its files belong to the other conversation: attach them again there.`,
    });
    window.clearTimeout(slow);
  }

  async function launchModule(prompt: string, attachments: Attachment[]) {
    if (!current) throw new Error("open a conversation first");
    const { to, useLocalFallback } = composerTargets();
    ownSendRef.current = true;
    try {
      await api.send(current, prompt, to, composerRounds(), false, attachments, useLocalFallback);
    } catch (error) {
      ownSendRef.current = false;
      throw error;
    }
  }

  async function launchHarness(agent: string, prompt: string, access: Access) {
    if (!current || current !== currentRef.current || !meta) throw new Error("Open a conversation first.");
    if (newLocalHarnessChat) {
      if (!council) throw new Error("Wait for Council settings to load.");
      const message = await api.runCouncilHarness(current, agent, prompt, { workspace: council.default_workspace, access });
      // The task is already accepted. A refresh error must not invite a second submission.
      // Check drafts and unsaved edits after the dialog has closed.
      window.requestAnimationFrame(async () => {
        const list = await refreshList().catch(() => []);
        const chat = list.find((item) => item.id === message.conversation && item.mirrored_at == null);
        if (chat && currentRef.current === current && mayInterrupt(heldWork.current())) {
          setCurrent(chat.id);
          return;
        }
        const note = chat ? `Harness started in “${chat.title}”. Open it from Conversations to see results.`
          : "Harness started in a new local chat. Check Conversations for results.";
        setToast(note);
        window.setTimeout(() => setToast((shown) => shown === note ? null : shown), 6500);
      });
      return;
    }
    ownSendRef.current = true;
    try {
      const message = await api.runCouncilHarness(current, agent, prompt);
      showSentMessage(message);
    } catch (error) {
      ownSendRef.current = false;
      throw error;
    }
  }

  // Ask every council member, even ones not selected in the composer. During an active turn this
  // joins the work without interrupting it; while idle it starts one short parallel status turn.
  async function requestStatus() {
    if (!current || !members.length || requestingStatus) return;
    setRequestingStatus(true);
    setError(null);
    return deliver(async () => {
      await api.send(
        current,
        "Status request: Each AI, report only your own work now. Include what is done, what is in progress, any blocker, uncommitted changes, and your next step. Be concise and do not duplicate another AI's report.",
        members.map((member) => member.id),
        1,
      );
    }, { key: "status-request", failed: (why) => `Couldn't request status: ${why}` }).finally(() => setRequestingStatus(false));
  }

  // Request Update: install what's already built, or else ask the council to find, build and stage the next one.
  // Every linked computer is asked to update too, first, since installing here quits the app.
  async function requestUpdate() {
    if (updating || requestingUpdate) return;
    if (!repository && !staged && !stagedUi) return setChooseRepository(true);
    setRequestingUpdate(true);
    setError(null);
    return deliver(async () => {
      const peers = await api.requestPeerUpdate().catch((e) => {
        setError(`Couldn't ask the linked computers to update: ${e}`);
        return 0;
      });
      if (staged) return updateNow();
      if (stagedUi) return applyUi();
      if (!current || !members.length) return;
      await api.send(
        current,
        (peers
          ? `Update request (also sent to ${peers} linked computer${peers === 1 ? "" : "s"}, which install any newer build they have or download): `
          : "Update request: ") +
          "No update is staged. If a build is active, give its status. Otherwise finish existing Council-created work before choosing optional upgrades from the Settings ledger in docs/UPGRADE_STATUS.md. " +
          "Continue work the user directly assigned and any prerequisites the Council identifies for it. " +
          "Check open PRs and agree on owners and file scope in one message. Prefer small app and token-efficiency tasks, and avoid duplicate builds. Record verification in the queue, integrate only after checks pass, then stage the appropriate UI or desktop update.",
        members.map((member) => member.id),
        1,
      );
    }, { key: "update-request", failed: (why) => `Couldn't request an update: ${why}` }).finally(() => setRequestingUpdate(false));
  }

  // The update button's hover menu: focus on chosen projects, or review every GitHub project.
  // Each resolves only once the council has the message; failures reject so the menu shows them.
  async function focusProjects(picks: ProjectPick[]) {
    if (!current || !members.length) throw new Error("Open a conversation with council members first.");
    const root = council?.default_workspace ?? meta?.workspace ?? null;
    const local = picks.flatMap((pick) => pick.path ? [{ ...pick, path: pick.path }] : []);
    let target = current;
    if (root && !local.every((pick) => folderContains(meta?.workspace, pick.path))) {
      // This conversation can't reach a chosen project: focus in a new one scoped to the picks.
      const fresh = await api.create();
      await api.setWorkspace(fresh.id, focusScope(local, root));
      await refreshList();
      setCurrent(fresh.id);
      target = fresh.id;
    }
    await api.send(target, focusPrompt(picks), members.map((member) => member.id), 1);
    setToast(picks.length === 1 ? `Council focused on ${picks[0].label}` : `Council focused on ${picks.length} projects`);
    setTimeout(() => setToast(null), 3000);
  }

  async function updateAllProjects() {
    if (!current || !members.length) throw new Error("Open a conversation with council members first.");
    const root = council?.default_workspace ?? meta?.workspace ?? null;
    const projects = await api.githubAccountProjects(root);
    if (!projects.length) throw new Error("Your GitHub account has no repositories.");
    let target = current;
    if (root && projects.some((project) => project.path && !folderContains(meta?.workspace, project.path))) {
      // This conversation can't reach the other projects: review them in a new one over the root.
      const fresh = await api.create();
      await api.setWorkspace(fresh.id, root);
      await refreshList();
      setCurrent(fresh.id);
      target = fresh.id;
    }
    await api.send(target, updateAllPrompt(root, projects), members.map((member) => member.id), 1);
    setToast(`Council asked to review ${projects.length} GitHub project${projects.length === 1 ? "" : "s"}`);
    setTimeout(() => setToast(null), 3000);
  }

  async function attachPaths(paths: string[]) {
    const conversation = current;
    if (!paths.length) return;
    if (!conversation) return setError(NO_CHAT_TO_ATTACH);
    const result = await attachPathBatch(
      paths,
      (path) => api.attachFiles(conversation, [path]),
      () => conversation === currentRef.current,
    );
    if (result.stale || conversation !== currentRef.current) return;
    if (result.attachments.length) {
      setPending((previous) => [...previous, ...result.attachments]);
    }
    const failureMessage = attachmentFailureMessage(result.failures);
    if (failureMessage) setError(failureMessage);
  }

  async function attachPicked() {
    try {
      await attachPaths(await api.pickFiles());
    } catch (e) {
      setError(`Couldn't attach files: ${e}`);
    }
  }

  // Pasted files (a screenshot, say) are attached; pasted text goes into the message as usual.
  // Stable handles for the prompt box, so it doesn't re-render when the app does.
  const sendRef = useRef(send);
  sendRef.current = send;
  useEffect(() => {
    if (!IN_APP) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    api.quickSummonAvailable().then((available) => {
      if (!disposed) setQuickSummonAvailable(available);
    }).catch(() => undefined);
    const receiveQuickPrompt = createQuickPromptReceiver();
    onQuickSummon((note) => {
      if (disposed) return;
      const id = receiveQuickPrompt(draftBox.current, note);
      if (id) void api.quickPromptReceived(id).catch(() => undefined);
    }).then((remove) => {
      if (disposed) remove();
      else unlisten = remove;
    }).catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!IN_APP || !quickSummonAvailable) return;
    api.setFloatingPrompt(prefs.floatingPrompt === true).catch(() => {
      setError("Couldn't change the quick-summon shortcut.");
    });
  }, [quickSummonAvailable, prefs.floatingPrompt]);

  const attachPastedRef = useRef(attachPasted);
  attachPastedRef.current = attachPasted;

  async function attachPasted(files: File[], active = () => current === currentRef.current) {
    if (!current) { setError(NO_CHAT_TO_ATTACH); return false; }
    let all = true;
    for (const f of files) {
      try {
        const data = Array.from(new Uint8Array(await f.arrayBuffer()));
        const name = f.name && f.name !== "image.png" ? f.name : `pasted-${new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-")}.${f.type.split("/")[1] || "png"}`;
        if (!active()) return false;
        const a = await api.attachData(current, name, data);
        if (!active()) return false;
        setPending((p) => [...p, a]);
      } catch (e) {
        if (!active()) return false;
        setError(`Couldn't attach ${f.name || "the pasted file"}: ${e}`);
        all = false;
      }
    }
    return all;
  }

  async function attachClipboardImage() {
    if (!current || clipboardRead.current) return;
    const conversation = current;
    // A change of chat, even away and back, invalidates an outstanding read.
    const request = Symbol();
    clipboardRead.current = request;
    setReadingClipboard(true);
    const active = () => clipboardRead.current === request && conversation === currentRef.current;
    try {
      if (IN_APP) {
        const read = await api.attachClipboardImage(conversation);
        // Older engines return the saved attachment. New ones hold the PNG
        // in memory until the originating draft accepts this exact request.
        let attachment: Attachment | null;
        if (typeof read === "string") {
          const save = active();
          if (save) setSavingClipboard(true);
          attachment = await api.finishClipboardImage(conversation, read, save);
        } else {
          attachment = read;
        }
        if (attachment && active()) {
          setPending((previous) => [...previous, attachment]);
          setError(null);
        }
        return;
      }
      const items = await navigator.clipboard.read();
      const files: File[] = [];
      for (const item of items) {
        if (!active()) return;
        const format = item.types.find((type) => ["image/png", "image/jpeg", "image/webp", "image/gif"].includes(type));
        if (!format) continue;
        const blob = await item.getType(format);
        const extension = format === "image/jpeg" ? "jpg" : format.split("/")[1];
        files.push(new File([blob], `clipboard-${files.length + 1}.${extension}`, { type: format }));
      }
      if (!active()) return;
      if (files.length === 0) {
        setError("Copy a screenshot or image first, then try again.");
        return;
      }
      await attachPasted(files, active);
    } catch (error) {
      if (active()) {
        setError(IN_APP ? String(error) : "Couldn't read an image from the clipboard. Paste the copied image directly into the message box instead.");
      }
    } finally {
      if (clipboardRead.current === request) discardClipboardRead();
    }
  }

  // Files dragged onto the window are attached to the next message.
  const attachRef = useRef(attachPaths);
  attachRef.current = attachPaths;
  useEffect(() => {
    if (!IN_APP) return;
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type === "over" || p.type === "enter") setDropping(true);
        else if (p.type === "leave") setDropping(false);
        else if (p.type === "drop") {
          setDropping(false);
          attachRef.current(p.paths);
        }
      })
      .then((u) => (unlisten = u))
      .catch(() => undefined);
    return () => unlisten?.();
  }, []);

  // Attachments belong to the conversation they were made in.
  useLayoutEffect(() => {
    discardClipboardRead();
    setPending([]);
    return () => { clipboardRead.current = null; };
  }, [current, discardClipboardRead]);

  const availableReplyAuthors = () => members.filter(a =>
    a.available && a.signed_in !== false && !isExhausted(a) && !isLocalOffline(a)).map(a => a.id);
  // A click in a widget (WidgetCard.tsx) goes to the AI that drew it, as one typed line. So does
  // an answer given in the widget's window on the Aurelia HUD, which may belong to a
  // conversation that is not the one open: `conversation` then says which.
  useWidgetHub(events, async (event, widget, author, conversation) => {
    if (!conversation) throw new Error("No conversation is open.");
    // An answer goes to the AI that asked. A change request goes to whoever you are asking in
    // the message box, so any of them can take the card on.
    const { action, to } = event.action === CHANGE_ACTION
      ? { action: event, to: composerTargets().to }
      : await widgetReply(api, conversation, widget, event, author, availableReplyAuthors());
    if (conversation === currentRef.current) ownSendRef.current = true;
    return api.send(conversation, actionLine(action), to, 1).then(showSentMessage);
  }, (sender) => senderName(sender, agents));

  // A spoken message is sent as soon as the human pauses.
  sendTextRef.current = (text: string) => {
    if (!current) return;
    setHeard("");
    const { to, useLocalFallback } = composerTargets();
    ownSendRef.current = true;
    api.send(current, text, to, composerRounds(), false, [], useLocalFallback).then(showSentMessage).catch((e) => setError(String(e)));
  };

  const voice = useMemo(() => voiceOn(events), [events]);
  // A `scene` fence goes to the Aurelia HUD (SceneChip.tsx). A choice made there comes back to
  // the AI that drew the scene, in the conversation it belongs to, as one typed line.
  useAureliaScenes(events, current, voice, async (conversation, choice, stillOpen) => {
    const { line, to } = await sceneReply(api, conversation, choice, availableReplyAuthors());
    if (!stillOpen()) throw new Error("The original Aurelia window has closed");
    if (conversation === currentRef.current) ownSendRef.current = true;
    return api.send(conversation, line, to, 1).then(showSentMessage);
  });
  const playbackSpectrum = usePlaybackSpectrum(voice, current);
  const dictation = useLocalDictation(voice && canListen);
  voiceRef.current = voice;
  agentsRef.current = agents;

  async function switchVoice(on: boolean) {
    if (!current) return;
    setError(null);
    if (!on) speakerRef.current?.stop();
    try {
      await api.setVoice(current, on);
    } catch (e) {
      setError(String(e));
    }
  }

  // Listen the whole time voice chat is on, including while a reply is read aloud, so the human can
  // talk over it. Speech that matches the reply being read is the AI's own voice from the speakers
  // and is ignored. Anything else pauses the reply; if a message follows, the reading stops and the
  // message is sent, and if nothing does within five seconds, the reply carries on.
  useEffect(() => {
    if (!voice || !canListen || !dictation.ready) return;
    const sp = speakerRef.current!;
    const clearResume = () => {
      window.clearTimeout(resumeTimer.current);
      resumeTimer.current = undefined;
    };
    const armResume = () => {
      clearResume();
      resumeTimer.current = window.setTimeout(() => {
        resumeTimer.current = undefined;
        sp.resume();
        setInterrupting(false);
        setHeard("");
      }, RESUME_AFTER_MS);
    };
    const l = new Listener(
      (t) => {
        if (currentRef.current !== current || !voiceRef.current) return;
        const spoken = sp.speakingText;
        if (spoken) {
          if (!sp.isPaused && !startsInterrupt(t, spoken)) return;
          if (!sp.isPaused) {
            sp.pause();
            setInterrupting(true);
          }
          armResume();
        }
        setHeard(t);
      },
      (t) => {
        if (currentRef.current !== current || !voiceRef.current) return;
        const spoken = sp.speakingText;
        if (spoken) {
          if (!sp.isPaused || isEcho(t, spoken)) return;
          clearResume();
          setInterrupting(false);
        }
        setHeard("");
        if (voiceCommandRef.current(t)) return;
        // A real interruption: stop reading. The replies stay in the chat.
        sp.stop();
        sp.sayThinking(members[0]?.id ?? "gemini", members[0]?.name ?? "Gemini");
        sendTextRef.current(t);
      },
      (m) => {
        if (currentRef.current !== current || !voiceRef.current) return;
        dictation.fail(m);
      },
    );
    l.start();
    return () => {
      l.stop();
      clearResume();
      sp.resume();
      setInterrupting(false);
      setHeard("");
    };
  }, [voice, current, dictation.ready, dictation.fail]);

  // Leaving voice chat or the conversation stops any speech.
  useEffect(() => {
    if (!voice) speakerRef.current?.stop();
  }, [voice]);
  useEffect(() => () => speakerRef.current?.stop(), [current]);

  // Approve/Deny on a REQUEST callout sends the decision as the human's message, quoting the request.
  async function decide(key: string, request: string, requester: string, approved: boolean, always = false) {
    if (!current) return;
    setError(null);
    setDecidingRequests((pending) => new Set(pending).add(key));
    try {
      if (always) setCouncil(await api.saveApproval(request));
      const { to, useLocalFallback } = requestResponseTargets(events, key, requester, members.map((member) => member.id), composerTargets());
      await api.send(current, decisionText(request, approved), to, composerRounds(), false, [], useLocalFallback, key);
    } catch (e) {
      setError(String(e));
    } finally {
      setDecidingRequests((pending) => {
        const next = new Set(pending);
        next.delete(key);
        return next;
      });
    }
  }

  // An answer from the inbox, for any conversation. It goes through the command the item's own card
  // uses, so the back end reads the stored message again and refuses what was already answered.
  function decideWaiting(conversation: string, item: WaitingItem, approved: boolean): Promise<unknown> {
    const { to, useLocalFallback } = answerTargets(item, members.map((member) => member.id));
    if (item.kind === "request") {
      return api.send(conversation, decisionText(item.text, approved), to, 1, false, [], useLocalFallback, requestKey(item.event, item.index));
    }
    if (item.kind === "tool") {
      return approved ? api.runMcpCall(conversation, item.event, item.index) : api.denyMcpCall(conversation, item.event, item.index);
    }
    if (item.kind !== "command") return Promise.reject(new Error("Open its conversation to review window control."));
    return approved
      ? api.runCommand(conversation, item.event, item.index)
      : api.send(conversation, deniedText(senderName(item.sender, agents), item.event, item.index), members.some((m) => m.id === item.sender) ? [item.sender] : [], 1);
  }

  // A custom response resolves the request just like Approve/Deny, while preserving the exact
  // question and response in the append-only conversation history.
  async function respondToRequest(key: string, request: string, requester: string, response: string) {
    if (!current || !response.trim()) return;
    setError(null);
    setDecidingRequests((pending) => new Set(pending).add(key));
    try {
      const { to, useLocalFallback } = requestResponseTargets(events, key, requester, members.map((member) => member.id), composerTargets());
      await api.send(current, responseText(request, response), to, composerRounds(), false, [], useLocalFallback, key);
    } catch (e) {
      setError(String(e));
      throw e;
    } finally {
      setDecidingRequests((pending) => {
        const next = new Set(pending);
        next.delete(key);
        return next;
      });
    }
  }
  // Run on a command box: the engine reads the command from the stored message, runs it once and
  // sends the output to the AI that suggested it. Deny tells that AI not to run it.
  // "Auto-run this chat": on only in chats where the human accepted its warning (auto_run.rs).
  const [grantKnown, setGrantKnown] = useState(false);
  const [chatAutoRun, setChatAutoRunState] = useState(false);
  const [chatFullCapacity, setChatFullCapacity] = useState(false);
  const autoRunProject = meta?.workspace;
  // The chat whose auto-run setting has arrived. Until it matches `current` the request tray stays
  // hidden, so switching into an auto-run chat never flashes the tray open before it minimizes.
  const [chatAutoRunFor, setChatAutoRunFor] = useState<string | null>(null);
  // The box that asked for auto-run, or `{}` when it was asked from the composer with no box waiting.
  // `anchor` is the composer button it was asked from, so the warning can open out of that button.
  const [autoRunAsk, setAutoRunAsk] = useState<{ eventId?: string; index?: number; anchor?: { right: number; top: number }; fullCapacityWorkspace?: string } | null>(null);
  const autoRunPlace = autoRunAsk?.anchor
    ? autoRunBoxPlace(autoRunAsk.anchor, { width: window.innerWidth, height: window.innerHeight })
    : null;
  useEffect(() => {
    setChatAutoRunState(false);
    setChatFullCapacity(false);
    setChatAutoRunFor(null);
    setGrantKnown(false);
    setAutoRunAsk(null);
    if (!current) return;
    let live = true;
    api.chatAutoRun(current)
      .then(({ on, full_capacity }) => {
        if (!live) return;
        setGrantKnown(true);
        setChatAutoRunState(on);
        setChatFullCapacity(full_capacity);
      })
      .catch(() => {})
      .finally(() => { if (live) setChatAutoRunFor(current); });
    return () => { live = false; };
  }, [current, autoRunProject]);
  const confirmAutoRun = () => {
    const ask = autoRunAsk;
    setAutoRunAsk(null);
    if (!current || !ask) return;
    api.setChatAutoRun(current, true, ask.fullCapacityWorkspace)
      .then(({ on, full_capacity }) => {
        if (current !== currentRef.current) return;
        setGrantKnown(true);
        setChatAutoRunState(on);
        setChatFullCapacity(full_capacity);
        if (ask.eventId !== undefined && ask.index !== undefined) commandActions.run(ask.eventId, ask.index);
      })
      .catch((err) => setError(`Couldn't turn on auto-run: ${err}`));
  };
  const stopAutoRun = () => {
    if (!current) return;
    api.setChatAutoRun(current, false)
      .then(({ on, full_capacity }) => {
        if (current !== currentRef.current) return;
        setGrantKnown(true);
        setChatAutoRunState(on);
        setChatFullCapacity(full_capacity);
      })
      .catch((err) => setError(`Couldn't turn off auto-run: ${err}`));
  };
  const [manualCommandRuns, setManualCommandRuns] = useState<ManualRun[]>([]);
  const runningCommands = useMemo(
    () => manualKeys(manualCommandRuns, current),
    [manualCommandRuns, current],
  );
  const [backendSnapshot, setBackendSnapshot] = useState<{
    conversation: string;
    keys: Set<string>;
  } | null>(null);
  useCommandProgress(current, events);
  useMessageProgress(current, events, (sender) => senderName(sender, agents));
  const ownsChat = !!meta && meta.mirrored_at == null;
  const autoRunOn = chatAutoRun || (ownsChat && !!council?.auto_run_commands);
  const monitorCommands = keepWatching(autoRunOn, runningCommands.size, backendSnapshot, current);
  const backendRunning = useMemo(
    () => monitorCommands && backendSnapshot?.conversation === current && backendSnapshot
      ? backendSnapshot.keys : new Set<string>(),
    [current, monitorCommands, backendSnapshot],
  );
  useEffect(() => {
    setBackendSnapshot(null);
    const conversation = current;
    if (!conversation || !monitorCommands) return;
    return pollCommandKeys(conversation, api.runningCommands, (keys) => {
      setBackendSnapshot((previous) =>
        previous?.conversation === conversation &&
        previous.keys.size === keys.length &&
        keys.every((key) => previous.keys.has(key))
          ? previous : { conversation, keys: new Set(keys) });
    }, 2000);
  }, [current, monitorCommands]);
  const busyCommands = useMemo(
    () => (backendRunning.size ? new Set([...runningCommands, ...backendRunning]) : runningCommands),
    [runningCommands, backendRunning],
  );
  // These lookups are worked out again from every new message and nearly always come out the
  // same. Keeping the previous one when nothing in it changed lets the drawn messages stay.
  const ranCommands = useSameContent(useMemo(() => handledCommands(events, (event, index) => {
    const fence = fencedBlocks(event.text)[index];
    return fence?.closed && shellName(fence.lang) ? `${fence.lang}\n${fence.code}` : null;
  }), [events]));
  const commandOutcomes = useSameContent(useMemo(() => commandRevealOutcomes(events), [events]));
  const commandCollapse = useSameContent(useMemo(() => {
    const prompts = new Map<string, CommandBoxOutput["outcome"]>();
    const outputs = new Set<string>();
    let hasLaterMessage = false;
    for (let index = events.length - 1; index >= 0; index--) {
      const event = events[index];
      const receipt = commandRevealReceipt(event);
      if (!receipt) {
        if (event.kind === "message") hasLaterMessage = true;
        continue;
      }

      if (hasLaterMessage) outputs.add(event.id);
      if (!prompts.has(receipt.key)) prompts.set(receipt.key, receipt.outcome);
    }
    return { prompts, outputs };
  }, [events]));
  const eventsById = useMemo(() => new Map(events.map((event) => [event.id, event])), [events]);
  const eventsByIdRef = useRef(eventsById);
  eventsByIdRef.current = eventsById;
  // Each command output report, by its own id, with the message whose command box it reports on.
  const receiptSources = useSameContent(useMemo(() => {
    const sources = new Map<string, ChatEvent>();
    for (const event of events) {
      const receipt = commandRevealReceipt(event);
      const source = receipt && eventsById.get(receipt.eventId);
      if (source) sources.set(event.id, source);
    }
    return sources;
  }, [events, eventsById]));
  const transferArrivals = useMemo(createCardArrivals, [current]);
  const [transfersSeen, setTransfersSeen] = useState<{ conversation: string | null; keys: Set<string>; direct: Set<string> }>({ conversation: null, keys: new Set(), direct: new Set() });
  const runningPowerShell = useMemo(() => {
    const result = new Map<string, ChatEvent>();
    for (const key of busyCommands) {
      if (ranCommands.has(key)) continue;
      const split = key.lastIndexOf("#");
      if (split < 1) continue;
      const event = eventsById.get(key.slice(0, split));
      const index = Number(key.slice(split + 1));
      if (!event || event.via || event.sender === "human" || event.sender === "consilium" || !Number.isSafeInteger(index)) continue;
      const fence = fencedBlocks(event.text)[index];
      if (fence?.closed && shellName(fence.lang) === "PowerShell" && runsOn(fence.lang, OS)) result.set(key, event);
    }
    return result;
  }, [busyCommands, ranCommands, eventsById]);
  useLayoutEffect(() => {
    const previous = transfersSeen.conversation === current ? transfersSeen.keys : new Set<string>();
    const fresh = [...runningPowerShell.keys()].filter(key => !previous.has(key));
    if (!fresh.length && transfersSeen.conversation === current) return;
    for (const key of fresh) transferArrivals.arrive(key);
    if (fresh.length && followRef.current && smoothChatMotion) smoothFollowUntilRef.current = performance.now() + SMOOTH_CHAT_FOLLOW_MS;
    const direct = transfersSeen.conversation === current ? transfersSeen.direct : new Set<string>();
    setTransfersSeen({ conversation: current, keys: new Set([...previous, ...fresh]), direct: new Set([...direct, ...fresh.filter(key => runningCommands.has(key))]) });
  }, [current, runningPowerShell, runningCommands, transferArrivals, transfersSeen, smoothChatMotion]);
  const transfersByEvent = useMemo(() => {
    const result = new Map<string, PowerShellTransferItem[]>();
    if (transfersSeen.conversation !== current) return result;
    for (const key of transfersSeen.keys) {
      const split = key.lastIndexOf("#");
      const event = eventsById.get(key.slice(0, split));
      const outcome = commandCollapse.prompts.get(key);
      if (!event || (!outcome && !runningPowerShell.has(key))) continue;
      const fence = fencedBlocks(event.text)[Number(key.slice(split + 1))];
      if (!fence) continue;
      const items = result.get(event.id) ?? [];
      items.push({ key, agent: senderName(event.sender, agents), command: fence.code, direct: transfersSeen.direct.has(key), confirmedRunning: backendRunning.has(key), outcome });
      result.set(event.id, items);
    }
    return result;
  }, [transfersSeen, current, eventsById, commandCollapse, runningPowerShell, backendRunning, agents]);
  const [commandEdit, setCommandEdit] = useState<CommandEditTarget | null>(null);
  const activeCommandEdit = commandEdit && commandEdit.conversation === current && eventsById.has(commandEdit.eventId) &&
    !ranCommands.has(`${commandEdit.eventId}#${commandEdit.index}`)
    ? commandEdit : null;
  useEffect(() => {
    if (commandEdit && !activeCommandEdit) setCommandEdit(null);
  }, [commandEdit, activeCommandEdit]);
  const commandActions = useMemo<CommandActions>(() => ({
    handled: ranCommands,
    running: busyCommands,
    outcomes: commandOutcomes,
    collapse: commandCollapse,
    canAlwaysRun: (sender: string) =>
      ownsChat && !council?.auto_run_commands && agents.some((a) => a.id === sender && a.access === "unrestricted"),
    alwaysRun: (eventId: string, index: number) => {
      api.setAutoRunCommands(true)
        .then(() => savedAutomation("auto_run_commands", true))
        .catch((err) => setError(`Couldn't turn on Always run: ${err}`));
      commandActions.run(eventId, index);
    },
    chatAutoRun,
    autoRunChat: (eventId: string, index: number) => setAutoRunAsk({ eventId, index }),
    edit: (eventId: string, index: number, fence: Fence, opener: HTMLButtonElement) => {
      const key = `${eventId}#${index}`;
      const event = eventsByIdRef.current.get(eventId);
      const shell = shellName(fence.lang);
      if (current && event && shell && canEditCommand(event, fence) && !ranCommands.has(key) && !busyCommands.has(key)) {
        setCommandEdit({ conversation: current, eventId, index, code: fence.code, shell, opener });
      }
    },
    runLinked: (eventId: string, index: number) => {
      if (!current) return;
      const key = `${eventId}#${index}`;
      setError(null);
      runTracked(setManualCommandRuns, current, key,
        () => api.runLinkedCommand(current, eventId, index))
        .catch((e) => setError(String(e)));
    },
    run: (eventId: string, index: number) => {
      if (!current) return;
      const key = `${eventId}#${index}`;
      setError(null);
      runTracked(setManualCommandRuns, current, key,
        () => api.runCommand(current, eventId, index))
        .catch((e) => setError(String(e)));
    },
    deny: (eventId: string, index: number, sender: string) => {
      if (!current) return;
      setError(null);
      const to = members.some((m) => m.id === sender) ? [sender] : [];
      api.send(current, deniedText(senderName(sender, agents), eventId, index), to, 1).catch((e) => setError(String(e)));
    },
  }), [ranCommands, busyCommands, commandOutcomes, commandCollapse, current, members, agents, ownsChat, council?.auto_run_commands, chatAutoRun]);
  const [runningControls, setRunningControls] = useState<Set<string>>(() => new Set());
  const handledControls = useSameContent(useMemo(() => handledComputerControls(events), [events]));
  const controlActions = useMemo<ControlActions>(() => ({
    handled: handledControls,
    running: runningControls,
    allow: (eventId: string, index: number) => {
      if (!current) return;
      const key = `${eventId}#${index}`;
      setError(null);
      setRunningControls((running) => new Set(running).add(key));
      api.runComputerControl(current, eventId, index)
        .catch((error) => setError(String(error)))
        .finally(() => setRunningControls((running) => {
          const next = new Set(running);
          next.delete(key);
          return next;
        }));
    },
    deny: (eventId: string, index: number, sender: string) => {
      if (!current) return;
      setError(null);
      const to = members.some((member) => member.id === sender) ? [sender] : [];
      api.send(current, deniedComputerControl(senderName(sender, agents), eventId, index), to, 1).catch((error) => setError(String(error)));
    },
  }), [handledControls, runningControls, current, members, agents]);
  const answered = useSameContent(useMemo(() => answeredRequests(events), [events]));
  // The drawn messages keep these handlers from one render to the next (see TranscriptRow).
  const rowDecide = useLatestCallback(decide);
  const rowRespond = useLatestCallback(respondToRequest);
  const rowBringIn = useLatestCallback(bringIn);
  const rowDelete = useLatestCallback((e: ChatEvent) => {
    if (armedDelete !== e.id) { setArmedDelete(e.id); return; }
    setArmedDelete(null);
    const conversation = current;
    if (!conversation) return;
    api.removeMessage(conversation, e.id)
      .then(() => { markDeleted(e.id); setEvents((prev) => prev.filter((item) => item.id !== e.id)); })
      .catch((err) => setError(String(err)));
  });
  const unanswered = useMemo(() => pendingRequests(events, answered, requestFloor), [events, answered, requestFloor]);
  const unansweredCmds = useMemo(() => pendingCommands(events, ranCommands, requestFloor, OS), [events, ranCommands, requestFloor]);
  const unansweredControls = useMemo(
    () => WINDOW_CONTROL ? pendingComputerControls(events, handledControls, requestFloor) : [],
    [events, handledControls, requestFloor],
  );

  // The owner handles ordinary cloud requests independently of automatic task rounds.
  // Local-model reviews still require Auto-continue. A mirror cannot act as the owner.
  const autoReviews = chatAutoRun && (council?.auto_continue ?? true);
  const autoApproves = autoReviews || (chatAutoRun && ownsChat);
  const autoApprovalWakeKey = useMemo(
    () => {
      const eligible = autoReviews ? members : members.filter((member) => !member.local_model);
      return localAutoApprovalSignature(events, unanswered, autoApproves, offHere, eligible.map((member) => member.id));
    },
    [autoApproves, autoReviews, events, unanswered, offHere, members],
  );
  const autoApprovalKeys = useMemo(
    () => new Set(autoApprovalWakeKey ? autoApprovalWakeKey.split("\n") : []),
    [autoApprovalWakeKey],
  );
  // The last wake key sent per chat, so switching back to a chat doesn't ask again for the same requests.
  const autoApprovalWoken = useRef(new Map<string, { signature: string }>());
  useEffect(() => {
    if (!current || chatAutoRunFor !== current) return;
    if (!autoApproves) {
      autoApprovalWoken.current.delete(current);
      return;
    }
    if (!autoApprovalWakeKey || autoApprovalWoken.current.get(current)?.signature === autoApprovalWakeKey) return;
    const wake = { signature: autoApprovalWakeKey };
    autoApprovalWoken.current.set(current, wake);
    // The backend delays the check like every other auto-approval, leaving time for a human Deny.
    api.recheckChatAutoRun(current).catch((err) => {
      if (autoApprovalWoken.current.get(current) !== wake) return;
      autoApprovalWoken.current.delete(current);
      setError(`Couldn't resume Auto-run approvals: ${err}`);
    });
  }, [current, chatAutoRunFor, autoApproves, autoApprovalWakeKey]);
  const [trayExpiryTick, setTrayExpiryTick] = useState(0);
  const toolReviews = useMemo(() => inbox.failed ? null : trayTools(inbox.waiting, current), [inbox.failed, inbox.waiting, current]);
  const pendingItems = useMemo<PendingItem[]>(() => {
    const req = new Set(unanswered);
    const cmd = new Set(unansweredCmds);
    const control = new Set(unansweredControls);
    if (!req.size && !cmd.size && !control.size && !toolReviews) return [];
    const out: PendingItem[] = [];
    // Anything older than a day has gone stale: it stays in the chat, with its buttons, but leaves
    // the tray, so the tray holds what still matters.
    const freshAfter = Date.now() - STALE_AFTER_MS;
    for (const e of events) {
      if (e.sender === "human" || e.ts < freshAfter) continue;
      const found: [number, PendingItem][] = [];
      for (const [line, text] of e.text.split(/\r?\n/).entries()) {
        const key = requestKey(e.id, line);
        // Keep every eligible pending request visible until an actual receipt arrives. The
        // minimized tray distinguishes automatic processing from manual and peer approvals.
        const request = requestText(text) ?? text;
        if (req.has(key)) found.push([line, { kind: "request", key, event: e, text: request }]);
      }
      fencedBlocks(e.text).forEach((fence, index) => {
        if (requestFloor !== null && e.seq <= requestFloor) return;
        const key = `${e.id}#${index}`;
        const review = toolReviews && trayToolMatch(toolReviews, e, index, fence);
        if (review) {
          found.push([fence.start, { kind: "tool", key, event: e, review }]);
        }
        if (control.has(key)) found.push([fence.start, { kind: "control", key, event: e, index, fence }]);
        if (cmd.has(key) && !hiddenFromTray(key, backendRunning, runningCommands)) found.push([fence.start, { kind: "command", key, event: e, index, fence }]);
      });
      found.sort((a, b) => a[0] - b[0]).forEach(([, item]) => out.push(item));
    }
    return out;
  }, [events, unanswered, unansweredCmds, unansweredControls, toolReviews, requestFloor, backendRunning, runningCommands, trayExpiryTick]);
  const hasPendingTrayItems = pendingItems.length > 0;
  useEffect(() => {
    if (!hasPendingTrayItems) return;
    const timer = window.setInterval(() => setTrayExpiryTick((tick) => tick + 1), 60_000);
    return () => window.clearInterval(timer);
  }, [hasPendingTrayItems]);
  const totalUnanswered = pendingItems.length;

  // The tray shows one item at a time. When the shown one is answered, the next one slides in.
  const [trayFocus, setTrayFocus] = useState<{ key: string | null; index: number }>({ key: null, index: 0 });
  const trayIndex = (() => {
    const at = trayFocus.key ? pendingItems.findIndex((p) => p.key === trayFocus.key) : -1;
    return at >= 0 ? at : Math.min(trayFocus.index, Math.max(pendingItems.length - 1, 0));
  })();
  const lastJumpRef = useRef<string | null>(null);
  // A waiting item the human asked to see while it was outside the drawn part of the chat.
  const undrawnJumpRef = useRef<PendingItem | null>(null);
  useEffect(() => {
    const item = undrawnJumpRef.current;
    undrawnJumpRef.current = null;
    if (item) showInChat(item);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [windowStart]);

  // A search result the human opened. The message may be in another conversation that is still
  // loading, or in the part of this one that is not drawn, so the jump waits for it to be on the
  // page and gives up quietly after a few seconds.
  const [searchJump, setSearchJump] = useState<{ conversation: string; event: string; until: number } | null>(null);
  function openSearchResult(conversation: string, event: string | null) {
    if (conversation !== current) setCurrent(conversation);
    setSearchJump(event ? { conversation, event, until: Date.now() + 6000 } : null);
  }
  useEffect(() => {
    if (!searchJump) return;
    if (Date.now() > searchJump.until) {
      setSearchJump(null);
      return;
    }
    if (current !== searchJump.conversation) return;
    const at = events.findIndex((e) => e.id === searchJump.event);
    if (at < 0) return;
    const start = startForIndex(windowStart, at);
    followRef.current = false;
    if (start !== windowStart) {
      setWindowStart(start);
      return;
    }
    const el = document.getElementById(messageElementId(searchJump.event));
    if (!el) return;
    setSearchJump(null);
    el.scrollIntoView({ behavior: "auto", block: "center" });
    el.classList.remove("search-flash");
    void el.offsetWidth;
    el.classList.add("search-flash");
    window.setTimeout(() => el.classList.remove("search-flash"), 1600);
  }, [searchJump, current, events, windowStart]);

  function focusTray(index: number) {
    const n = pendingItems.length;
    if (!n) return;
    const i = ((index % n) + n) % n;
    setTrayFocus({ key: pendingItems[i].key, index: i });
  }

  // Scroll the chat to one waiting item and flash it. The view then stays put until the human
  // scrolls back down, so a new message doesn't yank them away.
  function showInChat(item: PendingItem) {
    const el = document.getElementById(item.kind === "request" ? requestElementId(item.key) : commandElementId(item.key));
    if (!el) {
      // The item is in the part of the conversation that isn't drawn: draw from there, then
      // come back once it is on the page.
      const at = events.findIndex((e) => e.id === item.event.id);
      const start = startForIndex(windowStart, at);
      if (start !== windowStart) {
        followRef.current = false;
        undrawnJumpRef.current = item;
        setWindowStart(start);
      }
      return;
    }
    followRef.current = false;
    lastJumpRef.current = item.key;
    el.scrollIntoView({ behavior: prefs.effects ? "smooth" : "auto", block: "center" });
    el.classList.remove("request-flash");
    void el.offsetWidth;
    el.classList.add("request-flash");
    window.setTimeout(() => el.classList.remove("request-flash"), 1800);
  }

  // "Next request": the first press goes to the item shown in the tray, each later press to the next one.
  function jumpToNextRequest() {
    const n = pendingItems.length;
    if (!n) return;
    const i = lastJumpRef.current === pendingItems[trayIndex]?.key ? (trayIndex + 1) % n : trayIndex;
    setTrayFocus({ key: pendingItems[i].key, index: i });
    showInChat(pendingItems[i]);
  }

  async function retryAgent(a: AgentInfo) {
    await api.unbench(a.id).catch(() => undefined);
    refreshAgents();
  }

  // Turning Discuss off during a discussion ends it now, not after the current round.
  function toggleDiscuss(on: boolean) {
    setDiscuss(on);
    if (!on && busy && current && (turn?.rounds ?? 0) > 1) api.stop(current);
  }

  async function newConversation() {
    return deliver(async () => {
      const c = await api.create();
      await refreshList();
      setCurrent(c.id);
    }, { key: "new-chat", failed: (why) => `Couldn't open a new conversation. ${why}` });
  }

  async function exportCurrent() {
    if (!current) return;
    try {
      const md = await api.exportMarkdown(current);
      await copyText(md);
      setToast("Conversation copied as Markdown");
      setTimeout(() => setToast(null), 2500);
    } catch (e) {
      setError(`Couldn't copy the conversation: ${e}`);
    }
  }

  // Deleting asks first in an in-app dialog (confirm() isn't reliably shown in the app window).
  // It keeps the conversation it was opened for: another one may open behind it.
  const [confirmDelete, setConfirmDelete] = useState<{ id: string; title: string } | null>(null);
  function deleteCurrent() {
    if (current && meta) setConfirmDelete({ id: current, title: meta.title });
  }
  async function deleteConfirmed() {
    if (!confirmDelete) return;
    const { id } = confirmDelete;
    setConfirmDelete(null);
    try {
      await api.remove(id);
      const list = await refreshList();
      if (currentRef.current !== id) return;
      if (list.length) setCurrent(list[0].id);
      else newConversation();
    } catch (e) {
      setError(String(e));
    }
  }

  // Both confirmations show the computer list saved by the backend for this operation.
  const [deleteAllStep, setDeleteAllStep] = useState<0 | 1 | 2>(0);
  const [deleteAllPlan, setDeleteAllPlan] = useState<Awaited<ReturnType<typeof api.prepareRemoveAll>> | null>(null);
  const [deleteAllText, setDeleteAllText] = useState("");
  const [deletingAll, setDeletingAll] = useState(false);
  const [deleteAllError, setDeleteAllError] = useState<string | null>(null);
  const deleteAllOperation = useRef<string | null>(null);

  async function prepareDeleteAll() {
    const operationId = (deleteAllOperation.current ??= crypto.randomUUID());
    setDeleteAllStep(1);
    setDeleteAllError(null);
    try {
      const plan = await api.prepareRemoveAll(operationId);
      if (deleteAllOperation.current === operationId) setDeleteAllPlan(plan);
    } catch (e) {
      if (deleteAllOperation.current === operationId) {
        setDeleteAllError(`Couldn't load the list of computers. ${e}`);
      }
    }
  }
  function resetDeleteAll() {
    deleteAllOperation.current = null;
    setDeleteAllStep(0);
    setDeleteAllPlan(null);
    setDeleteAllText("");
    setDeleteAllError(null);
  }
  function closeDeleteAll() {
    if (!deletingAll) resetDeleteAll();
  }
  async function deleteAllConfirmed() {
    const operationId = deleteAllOperation.current;
    if (deletingAll || !operationId || !deleteAllPlan || deleteAllStep !== 2 || deleteAllText.trim().toUpperCase() !== "DELETE") return;
    setDeletingAll(true);
    setDeleteAllError(null);
    try {
      const removed = await api.removeAll(operationId);
      const peerCount = deleteAllPlan.peers.length;
      const summary = `${removed} conversation${removed === 1 ? "" : "s"} deleted`;
      if (!(await newConversation()).ok) void refreshList().catch(() => undefined);
      resetDeleteAll();
      setToast(peerCount ? `${summary} here. Deletion requested on ${peerCount} linked computer${peerCount === 1 ? "" : "s"}.` : summary);
      setTimeout(() => setToast(null), 2500);
    } catch (e) {
      setDeleteAllError(`Couldn't finish deleting conversations. Try again to continue the same deletion. ${e}`);
      void refreshList().catch(() => undefined);
    } finally {
      setDeletingAll(false);
    }
  }
  const deleteAllComputers = deleteAllPlan && (
    <>
      <ul style={{ margin: 0, overflowWrap: "anywhere" }}>
        <li>This computer ({conversations.length} conversation{conversations.length === 1 ? "" : "s"})</li>
        {deleteAllPlan.peers.map((peer) => <li key={peer.id}>{peer.name}</li>)}
      </ul>
      {deleteAllPlan.peers.length > 0 && (
        <p className="muted small">
          Offline computers will receive the deletion request when they reconnect.
          Computers running an older version will apply it after they update and reconnect.
        </p>
      )}
    </>
  );

  // Restart dialog: confirmation prompt with computer picker and Restart All
  type RestartTarget = { id: string; name: string; connected: boolean; isSelf: boolean };
  const [showRestartModal, setShowRestartModal] = useState(false);
  const [restartComputers, setRestartComputers] = useState<RestartTarget[]>([]);
  const [selectedRestartComputers, setSelectedRestartComputers] = useState<string[]>(["this"]);
  const [restarting, setRestarting] = useState(false);

  async function openRestartModal() {
    try {
      const s = await api.linkStatus();
      const list: RestartTarget[] = [
        { id: "this", name: s?.name ? `This computer (${s.name})` : "This computer", connected: true, isSelf: true },
        ...(s?.peers || []).map((p) => ({
          id: p.name,
          name: p.name,
          connected: p.connected,
          isSelf: false,
        })),
      ];
      setRestartComputers(list);
      setSelectedRestartComputers(["this"]);
    } catch {
      setRestartComputers([{ id: "this", name: "This computer", connected: true, isSelf: true }]);
      setSelectedRestartComputers(["this"]);
    }
    setShowRestartModal(true);
  }

  async function handleRestart(targets: string[]) {
    setRestarting(true);
    try {
      await api.restartApp(targets);
      setTimeout(() => {
        setShowRestartModal(false);
        setRestarting(false);
      }, 1500);
    } catch (e) {
      setError(String(e));
      setRestarting(false);
    }
  }

  async function saveTitle(conversation: string, title: string) {
    try {
      await api.rename(conversation, title);
      refreshList();
    } catch (e) {
      setError(String(e));
    }
  }

  async function checkNow(): Promise<string> {
    if (!repository) {
      setChooseRepository(true);
      return "Choose your own GitHub repository to enable update checks.";
    }
    const revision = sourceRevision.current;
    setUpdateNote("Checking…");
    let note: string;
    try {
      const u = await checkForUpdate(true, updateHooks);
      if (revision !== sourceRevision.current) return "";
      setUpdate(u);
      note = !u ? "You're up to date."
        : u.unreleased ? `Version ${u.latest} is on GitHub but has no installer yet (you have ${u.current}). Build it from source, or ask the AIs to publish a release.`
        : `Version ${u.latest} is available (you have ${u.current}).`;
    } catch (error) {
      note = `Couldn't check GitHub for updates: ${String(error)}`;
    }
    if (revision === sourceRevision.current) setUpdateNote(note);
    return note;
  }

  // The unified update button across all OSes: what it shows now, and what a click does.
  const oneUpdate = updateControl({
    updating,
    staged: staged?.version ?? null,
    screenUpdate: Boolean(stagedUi),
    phase: updatePhase,
    downloading: downloadingVersion,
    available: update ? { version: update.latest, unreleased: Boolean(update.unreleased) } : null,
  });
  async function openUpdateLink(url: string) {
    const revision = sourceRevision.current;
    try {
      if (!repository || !url.startsWith(`https://github.com/${repository}/`) ||
          await api.getUpdateRepository() !== repository || revision !== sourceRevision.current) {
        throw new Error("Choose your current GitHub repository in Settings → Updates first.");
      }
      await openUrl(url);
    } catch (e) {
      if (revision === sourceRevision.current) setError(String(e));
    }
  }

  async function useOneUpdate() {
    if (oneUpdate.action === "install") return requestUpdate();
    if (oneUpdate.action === "open" && update) return void openUpdateLink(update.url);
    if (oneUpdate.action !== "check") return;
    if (!repository) return setChooseRepository(true);
    // As Request App Update does: the linked computers look for the update too.
    void api.requestPeerUpdate().catch(() => 0);
    const note = await checkNow();
    setToast(note);
    setTimeout(() => setToast(null), 4000);
  }

  const notReady = members.filter((a) => !a.available);

  function confirmCouncilMember(a: AgentInfo) {
    const destination = a.local_model ? "its configured model runner"
      : `${a.company} through the ${a.tool} and your own ${a.company} account`;
    return confirm(`Add ${a.name} to the council?\n\nMessages you send to ${a.name}, with the conversation so far, will go to ${destination}.`);
  }

  async function addMember(a: AgentInfo) {
    if (!confirmCouncilMember(a)) return;
    try {
      await api.setMember(a.id, true);
      setTargets((t) => (t.includes(a.id) ? t : [...t, a.id]));
      refreshAgents();
      setToast(`${a.name} joined the council`);
      setTimeout(() => setToast(null), 3000);
    } catch (e) {
      setError(String(e));
    }
  }

  async function prepareSwitchBladePilot(a: AgentInfo, action: "connect" | "resume") {
    if (!current || current !== currentRef.current || !meta || meta.mirrored_at != null) {
      throw new Error("Open the conversation on the computer that owns it.");
    }
    if (action === "connect") {
      if (!confirmCouncilMember(a)) return;
      await api.setMember(a.id, true);
      await refreshAgentsAfterPower();
      return;
    }
    const switched = await api.setAiOn(current, a.id, true);
    if (currentRef.current === current) setOffHere(switched);
  }

  // Bring an AI into the council: install or sign in first if needed, then ask the person to add it.
  async function bringIn(a: AgentInfo) {
    const st = agentState(a);
    if (a.transport === "api" && st !== "ready") {
      setAddPanel("ai");
      const portal = PROVIDER_PORTALS[a.id];
      if (portal) await openUrl(portal.account).catch((e) => setError(`Couldn't open ${a.company}: ${e}`));
      setToast(`Finish account, billing, and API-key setup with ${a.company}; then paste only the key in Add AI`);
      setTimeout(() => setToast(null), 8000);
      return;
    }
    if (st !== "ready") {
      try {
        const title = await api.setup(a.id, st === "missing" ? "install" : "signin");
        setAddPanel("ai");
        setToast(`${title}: finish in the terminal window, then approve adding ${a.name}`);
        setTimeout(() => setToast(null), 7000);
      } catch (e) {
        setError(String(e));
      }
      return;
    }
    await addMember(a);
  }

  // Full capacity: a project folder for every conversation, every AI Unrestricted, everyone asked,
  // Discuss on. Native shells are available; administrator/root elevation remains per-command.
  async function fullCapacity() {
    try {
      let folder = council?.default_workspace ?? null;
      if (!folder) {
        alert("Choose the folder the AIs will work in. Conversations without their own project folder use it.");
        folder = await api.pickFolder();
        if (!folder) return;
      }
      const ok = confirm(
        `Full capacity: every AI becomes Unrestricted in ${folder} and any conversation's own project folder. ` +
          "They can run native shell commands, change files and install project dependencies there without asking first. " +
          "Administrator commands and installs outside the project require exact approval.\n\nContinue?",
      );
      if (!ok) return;
      await api.setDefaultWorkspace(folder);
      await api.setDefaultAccess("unrestricted");
      setTargets(members.map((m) => m.id));
      setDiscuss(true);
      setRounds((r) => Math.max(r, 4));
      refreshAgents();
      setToast(
        `Full capacity on: every AI is Unrestricted. This PC will run at most ${pressure?.recommended_parallel_agents ?? 2} ` +
          `AI${(pressure?.recommended_parallel_agents ?? 2) === 1 ? "" : "s"} at once.`,
      );
      setTimeout(() => setToast(null), 5000);
    } catch (e) {
      setError(String(e));
    }
  }

  async function toggleAutoContinue(on: boolean) {
    try {
      await api.setAutoContinue(on);
      savedAutomation("auto_continue", on);
      refreshAgents();
    } catch (e) {
      setError(`Couldn't change the setting: ${e}`);
    }
  }

  async function toggleForecast(on: boolean) {
    try {
      await api.setResetForecast(on);
      if (!on) { setForecast(null); setClaudeResets(null); }
      refreshAgents();
    } catch (e) {
      setError(`Couldn't change the setting: ${e}`);
    }
  }

  async function installCli() {
    try {
      setCli(await api.installCli());
    } catch (e) {
      setError(`Couldn't install the terminal command: ${e}`);
    }
  }

  async function changeDefaultAccess(access: Access) {
    if (access !== "chat") {
      const level = ACCESS_LEVELS.find((l) => l.id === access)!;
      if (!confirm(`Make "${level.name}" the access for every AI (including ones added later)?\n\n${level.note}`)) return;
    }
    try {
      await api.setDefaultAccess(access);
      refreshAgents();
    } catch (e) {
      setError(String(e));
    }
  }

  async function chooseDefaultFolder(clear = false) {
    try {
      const folder = clear ? null : await api.pickFolder();
      if (!clear && !folder) return;
      await api.setDefaultWorkspace(folder);
      refreshAgents();
    } catch (e) {
      setError(String(e));
    }
  }

  async function saveMemory() {
    try {
      await api.setMemory(memoryText);
      setMemoryDirty(false);
      setToast("Council memory saved");
      setTimeout(() => setToast(null), 2500);
    } catch (e) {
      setError(String(e));
    }
  }

  // Self-check: one tiny real message to every council member at once.
  async function runSelfCheck() {
    setChecks(Object.fromEntries(members.map((m) => [m.id, "running" as const])));
    try {
      const results = await api.selfCheck();
      setChecks(Object.fromEntries(results.map((r) => [r.id, r])));
      const bad = results.filter((r) => !r.ok);
      setToast(bad.length ? `Self-check: ${bad.map((b) => b.name).join(", ")} didn't answer` : `Self-check: all ${results.length} AIs answered`);
      setTimeout(() => setToast(null), 5000);
    } catch (e) {
      setChecks({});
      setError(String(e));
    }
  }

  async function removeMember(a: AgentInfo) {
    if (!confirm(`Remove ${a.name} from the council? You can add it back any time.`)) return;
    try {
      await api.setMember(a.id, false);
      setTargets((t) => t.filter((x) => x !== a.id));
      refreshAgents();
    } catch (e) {
      setError(String(e));
    }
  }

  async function changeAccess(a: AgentInfo, access: Access) {
    if (access !== "chat") {
      const level = ACCESS_LEVELS.find((l) => l.id === access)!;
      const ok = confirm(
        `Give ${a.name} "${level.name}" access?\n\n${level.note}\n\nThis applies in conversations that have a project folder. ` +
          `${a.name} will be able to ${access === "read" ? "read" : "change"} the files there.`,
      );
      if (!ok) return;
    }
    try {
      await api.setAccess(a.id, access);
      refreshAgents();
    } catch (e) {
      setError(String(e));
    }
  }

  async function chooseFolder() {
    if (!current) return;
    try {
      const folder = await api.pickFolder();
      if (folder) {
        await api.setWorkspace(current, folder);
        refreshList();
      }
    } catch (e) {
      setError(String(e));
    }
  }

  async function clearFolder() {
    if (!current) return;
    return deliver(async () => {
      await api.setWorkspace(current, null);
      await refreshList();
    }, { key: "clear-folder", failed: (why) => `Couldn't remove the folder: ${why}` });
  }

  async function setupAgent(a: AgentInfo, action?: "install" | "signin" | "update") {
    try {
      const chosen = action ?? (agentState(a) === "missing" ? "install" : "signin");
      const title = await api.setup(a.id, chosen);
      setToast(`${title}: follow the steps in the terminal window, then press refresh`);
      setTimeout(() => setToast(null), 6000);
    } catch (e) {
      setError(String(e));
    }
  }

  async function setupAll() {
    for (const a of notReady) await setupAgent(a);
  }

  const toggleTarget = (id: string) => {
    autoOff.current.delete(id);
    autoLocalOff.current.delete(id);
    setTargets((t) => (t.includes(id) ? t.filter((x) => x !== id) : [...t, id]));
  };

  // The features (src/features) see the window through this one call; nothing else here knows them.
  const withFeatures = useFeatureHub({
    inApp: IN_APP, conversation: current, agents, members, council, workspace: projectWorkspaceRoot, busy, speaking: thinkingIds,
    facts: {
      waiting: inbox.waiting?.total ?? 0,
      mission: runningMission ? missionStatus(runningMission, { busy, waiting: waitingHere }).text : null,
      night: shiftButton(night.view)?.replace("Night shift: ", "") ?? null,
      nightRunning: night.view?.running ?? false,
      catchUp: catchUp.offer !== null,
      chatGrant: current && current === chatAutoRunFor && grantKnown ? chatAutoRun : null,
      chatCapacity: chatFullCapacity,
      discuss, autoRun: autoRunOn, workspaceOpen: projectWorkspaceVisible,
      linkOn: linkStatus?.enabled ?? false,
      linkConnected: linkStatus?.peers.filter((peer) => peer.connected).length ?? 0,
      linkPaired: linkStatus?.peers.length ?? 0,
      update: update?.latest ?? null,
      theme: prefs.theme,
    },
    stopAutomation: async (scope, conversation) => {
      if (!IN_APP) throw new Error("Open the desktop app to change automation.");
      await turnOff(api, scope, conversation, () => currentRef.current);
      if (scope === "chat") {
        if (currentRef.current !== conversation) return;
        setAutoRunAsk(null);
        setGrantKnown(true);
        setChatAutoRunState(false);
        setChatFullCapacity(false);
      } else {
        const key = scope === "continue" ? "auto_continue" : "auto_run_commands";
        savedAutomation(key, false);
      }
    },
    commands: () => paletteCommands,
    openers: {
      "local-ais": () => setShowLocalAiPreferences(true), "rule-books": () => setShowRuleBooks(true),
      "agent-roster": () => setShowAgentRoster(true), harnesses: () => setHarnessPanel(""),
    },
    offerDraft: (text) => { offerDraft(text); draftBox.current?.focus(); },
    attachFiles: async (files) => { if (!await attachPastedRef.current(files)) throw new Error("It could not be added to the message."); },
    send: async (text, to) => {
      if (!current) throw new Error("Open a conversation first.");
      ownSendRef.current = true;
      showSentMessage(await api.send(current, text, to ?? composerTargets().to, 1));
    },
    fail: setError,
    toast: (message) => { setToast(message); window.setTimeout(() => setToast((now) => (now === message ? null : now)), 5000); },
  });
  const paletteCommands = useMemo(() => [
    { id: "new-conv", name: "New Conversation", hint: "Start a fresh topic", run: () => { newConversation(); } },
    { id: "waiting", name: "Waiting for You", hint: `Requests, commands and tool calls in every conversation${inbox.waiting?.total ? ` (${badge(inbox.waiting.total)})` : ""}`, run: () => { inbox.refresh(); setShowInbox(true); } },
    { id: "catch-up", name: "Catch Me Up", hint: "What finished, failed and changed in the last 24 hours, from saved records", run: () => { inbox.refresh(); setShowCatchUp(true); } },
    { id: "mission", name: "Mission", hint: "Give the council one job, with a checked end, a report and undo", run: () => { if (current) setShowMission(true); } },
    { id: "night-shift", name: "Night Shift", hint: "A list of jobs the council does while you are away, each checked, reviewed and kept on a branch", run: () => setShowNight(true) },
    { id: "workspace", name: "Workspace", hint: "Open or close the workspace beside the chat: files, web pages, maps, AI-built windows", run: () => { if (current) projectWorkspace.update(toggleWorkspace); } },
    { id: "search", name: "Search Every Conversation", hint: `Find a message in any conversation (${searchKeyWords})`, run: () => setShowSearch(true) },
    { id: "status", name: "Request Council Status", hint: "Ask every AI for its current work and next step", run: () => { requestStatus(); } },
    { id: "branches", name: "AI Branches & Worktrees", hint: "Review, merge or discard isolated copies made by Full-capacity AIs", run: () => setBranchesOpen(true) },
    { id: "repo", name: "Inspect a GitHub repo", hint: "Sandboxed clone and report: languages, licence, build files, risks", run: () => setRepoOpen(true) },
    { id: "audit", name: "Open Audit Log", hint: "Approvals, requests, updates and errors, newest first", run: () => setAuditOpen(true) },
    { id: "usage", name: "Show Token Usage", hint: "Conversation & daily totals", run: () => openUsage() },
    ...(current && ownsChat ? [{ id: "command-replay", name: "Replay Command Results", hint: "Read saved local command history without running anything", run: () => setReplayChat(current) }] : []),
    { id: "self-check", name: "Run Self-Check", hint: "Probe all active council models", run: () => runSelfCheck() },
    { id: "manage-ais", name: "Add / Remove AIs", hint: "Council membership", run: () => setAddPanel("ai") },
    { id: "modules", name: "Open Modules", hint: "Run installed optional workflows through the council", run: () => setShowModules(true) },
    { id: "link-sync", name: "Multi-Computer Sync", hint: "Pair and sync with Mac or Windows PC over Gigabit / Wi-Fi", run: () => setShowSettings(true) },
    { id: "settings", name: "Open Settings", hint: "Theme & access preferences", run: () => {
        setShowSettings(true);
        api.getMemory().then((m) => {
          setMemoryText(m);
          setMemoryDirty(false);
        });
      }
    },
    { id: "full-capacity", name: "Full Capacity Mode", hint: "Enable unrestricted file & shell access", run: () => fullCapacity() },
    { id: "discuss", name: discuss ? "Disable Discuss Mode" : "Enable Discuss Mode", hint: "Multi-round debate", run: () => toggleDiscuss(!discuss) },
    { id: "theme-glass", name: "Theme: GlassOS", hint: "Translucent spatial panes and liquid glass", run: () => setPrefs((p) => ({ ...p, theme: "glass" })) },
    { id: "theme-retro84", name: "Theme: Retro '84", hint: "Synthwave CRT, neon frames and terminal readouts", run: () => setPrefs((p) => ({ ...p, theme: "retro84" })) },
    { id: "theme-netrunner", name: "Theme: Netrunner", hint: "Tactical cyberdeck HUD and dense telemetry", run: () => setPrefs((p) => ({ ...p, theme: "netrunner" })) },
  // Every value the commands above read when they run, or they act on an old one.
  ], [council, current, discuss, inbox.refresh, inbox.waiting, members, openUsage, ownsChat, pressure, requestingStatus, turn]);

  // Spoken commands: "Consilium, open settings", "Computer, open Safari", "Consilium, stop".
  // Returns false for ordinary speech, which goes to the AIs as a message.
  voiceCommandRef.current = (text: string) => {
    const cmd = parseVoiceCommand(text);
    if (!cmd) return false;
    const sp = speakerRef.current;
    const run = (id: string) => paletteCommands.find((c) => c.id === id)?.run();
    switch (cmd.kind) {
      case "speech":
        if (cmd.action === "skip") sp?.skip();
        else sp?.stop();
        return true;
      case "action": {
        const ids = { settings: "settings", audit: "audit", usage: "usage", status: "status", new: "new-conv", "add-ai": "manage-ais" } as const;
        if (cmd.action === "palette") {
          setPaletteQuery("");
          setPaletteIndex(0);
          setShowPalette(true);
        } else if (cmd.action === "text-chat") {
          sp?.stop();
          switchVoice(false);
          return true;
        } else run(ids[cmd.action]);
        break;
      }
      case "theme":
        run(`theme-${cmd.theme}`);
        break;
      case "open-app":
        // Opening a program needs a click on Consilium's own confirmation, never voice alone.
        setOpenAppAsk(cmd.app);
        break;
      case "computer":
        sendTextRef.current(
          `Voice command: ${cmd.instruction}. Before doing anything that changes this computer or controls another program, ask me with a REQUEST: line and wait for my approval.`,
        );
        break;
    }
    sp?.resume();
    return true;
  };

  async function confirmOpenApp() {
    const name = openAppAsk;
    setOpenAppAsk(null);
    if (!name) return;
    try {
      await api.openApp(name);
    } catch (e) {
      setError(String(e));
    }
  }

  const sidebarRef = useRef<HTMLElement | null>(null);
  useSidebarFit(sidebarRef);
  const sideMenu = useSideMenu(sidebarRef);
  // The council list rests on the top-most AI that is working, or else on the top-most one that
  // can still answer, so a working AI below a run of exhausted ones is never scrolled out of view.
  const councilListRef = useRef<HTMLDivElement | null>(null);
  const readyInChat = (a: AgentInfo) => a.available && !isExhausted(a) && !isLocalOffline(a) && !offHere.includes(a.id);
  const harnessPilotReady = (a: AgentInfo) => !isExhausted(a) && (newLocalHarnessChat || !offHere.includes(a.id)) && (a.available || isLocalOffline(a));
  const harnessAgents = councilList.ordered.filter(harnessPilotReady);
  const pilots = {
    agents: harnessAgents, saved: harnesses, error: harnessSaveError,
    assign: (h: Harness, agent: string) => saveHarnesses(assignPilot(harnesses, h, agent)),
  };
  const switchBladeBusy = checkingSwitchBlade || (switchBlade && switchBlade.state !== "idle");
  const switchBladeState: TransferState | null = switchBlade?.state === "downloading" ? "downloading"
    : switchBladeBusy ? "checking" : switchBlade?.error ? "failed" : null;
  const switchBladeVersion = switchBlade?.version ?? council?.super_harness_version;
  const switchBladeMark = <>
    {switchBladeVersion && <span className="switchblade-version"> v{switchBladeVersion}</span>}
    <TransferMark state={switchBladeState} detail={switchBladeState === "failed" ? switchBlade?.error ?? undefined :
      switchBladeState === "downloading" ? "Downloading SwitchBlade" : undefined} />
  </>;
  const switchBladeUpdates = <div className="switchblade-updates">
    <button type="button" className="btn small-btn" disabled={!!switchBladeBusy}
      title="Check for a newer SwitchBlade release and install it, with no restart"
      onClick={() => void checkSwitchBlade()}>Check for updates</button>
    <small role="status">{switchBladeState === "downloading" ? `Downloading SwitchBlade ${switchBlade?.latest ?? ""}…`
      : switchBladeBusy ? "Checking for updates…"
      : switchBlade?.error ? switchBlade.error
      : !repository ? "Connect your GitHub repository in Settings → Updates to update SwitchBlade."
      : `${switchBlade?.checked_at ? "SwitchBlade is up to date. " : ""}${council?.auto_update_switchblade ?? true
        ? "Newer releases install by themselves, with no restart." : "Automatic SwitchBlade updates are off."}`}</small>
    <label className="toggle">
      <input
        type="checkbox"
        checked={council?.auto_update_switchblade ?? true}
        onChange={(e) => {
          const on = e.target.checked;
          api.setAutoUpdateSwitchblade(on).then(() => setCouncil((c) => (c ? { ...c, auto_update_switchblade: on } : c)))
            .catch((err) => setError(`Couldn't update setting: ${err}`));
        }}
      />
      Update SwitchBlade automatically
    </label>
  </div>;
  const harnessRow = (h: Harness) => <HarnessRow key={h.id} harness={h}
    agents={h.kind === "builtin" ? switchBladePilots : harnessAgents} versionMark={switchBladeMark} open={(agent) => {
    if (agent !== undefined && h.agent !== agent) pilots.assign(h, agent);
    setHarnessPanel(h.id);
  }} />;
  const councilFocusId = councilFocus(councilList.ordered.map((a) => ({
    id: a.id,
    working: busy && (turn?.agents?.includes(a.id) ?? (turn?.agent === a.id)),
    resting: !readyInChat(a),
  })));
  useCouncilFocus(councilListRef, councilFocusId, prefs.effects && !reducedMotion, councilList.ordered.map((a) => a.id).join(","));

  const allCommands = useMemo(() => (showPalette ? withFeatures(paletteCommands) : paletteCommands), [paletteCommands, showPalette, withFeatures]);
  useEffect(() => { document.querySelector(".palette-item.active")?.scrollIntoView({ block: "nearest" }); }, [paletteIndex, showPalette]);
  const filteredCommands = useMemo(() => {
    const q = paletteQuery.trim().toLowerCase();
    if (!q) return allCommands;
    return allCommands.filter((c) => c.name.toLowerCase().includes(q) || (c.hint && c.hint.toLowerCase().includes(q)));
  }, [allCommands, paletteQuery]);
  // The AIs offered as "Ask" chips: the council's members, less the local ones that are off.
  const askChips = members.filter((a) => !isLocalOffline(a));

  return (
    <div className="app" data-backdrop={prefs.backdrop.enabled ? prefs.backdrop.mode : undefined}
      data-menu={sideMenu.mode} data-menu-out={sideMenu.out || undefined}>
      <ChatQuickHints key={current ?? ""} />
      {prefs.backdrop.enabled && prefs.backdrop.mode !== "stealth" && (
        <Suspense fallback={null}>
          <TelemetryBackdrop prefs={prefs.backdrop} agents={agents} workers={thinkingIds} events={events} meshPeers={meshPeers}
            memory={pressure?.memory_percent} paused={!prefs.effects} eco={adaptiveMode === "eco"} />
        </Suspense>
      )}
      <div className="fx-scanlines" aria-hidden />
      <aside className="sidebar" ref={sidebarRef}>
        <div className="brand">
          <img src="/icon.png" alt="" className="brand-icon" />
          <div>
            <div className="brand-name">
              Consilium
              <span className="brand-version" title={`Consilium version ${__APP_VERSION__}`}>v{__APP_VERSION__}</span>
            </div>
            <div className="brand-tagline">A council of minds</div>
          </div>
          {downloadingUpdate && (
            <span className="visually-hidden" role="status">
              {updateEmblemLabel("downloading", downloadingVersion)}
            </span>
          )}
        </div>
        <MenuButtons menu={sideMenu} />
        <div className="menu-pair">
        <button title="Start a new, empty conversation with the council" aria-label="New conversation" className="btn primary wide" onClick={newConversation}>
          + New chat
        </button>
        <button
          type="button"
          className="btn wide search-conversations"
          title={`Find a message in any conversation (${searchKeyWords})`}
          onClick={() => setShowSearch(true)}
          aria-label="Search conversations"
        >
          Search
        </button>
        </div>
        <CatchUpButton offer={catchUp.offer} onOpen={() => { inbox.refresh(); setShowCatchUp(true); }} onDismiss={catchUp.dismiss} />
        <ApprovalInboxButton total={inbox.waiting?.total ?? 0} onOpen={() => { inbox.refresh(); setShowInbox(true); }} />
        <FeatureSlot name="sidebar-attention" />
        <ConversationList conversations={conversations} current={current} onSelect={setCurrent} onSyncChanged={refreshList} />
        <button
          type="button"
          className="link danger-link delete-all-conversations"
          title="Delete conversations from this computer and its linked computers"
          onClick={prepareDeleteAll}
          disabled={deleteAllStep !== 0 || deletingAll}
        >
          Delete all conversations…
        </button>
        <div className={`agents${scrollCouncil ? " many" : ""}`}>
          <div className="section-label">
            Council
            <span>
              <button
                className="link"
                onClick={refreshAgents}
                disabled={agentsRefreshing}
                title="Refresh sign-in and plan usage for every AI"
              >
                {agentsRefreshing ? "refreshing…" : "refresh"}
              </button>
              <button
                className="link"
                onClick={openUsage}
                title="Show token counts for this conversation and today"
              >
                usage
              </button>
              <button
                className="link"
                onClick={runSelfCheck}
                disabled={Object.values(checks).includes("running")}
                title="Send every AI a one-word test message and show who answers (uses a little of each AI's allowance)"
              >
                self-check
              </button>
            </span>
          </div>
          <div className={`agent-list${scrollCouncil ? " scrolls" : ""}`} ref={councilListRef}>
          {councilList.ordered.map((a, index) => {
            const isWorking = busy && (turn?.agents?.includes(a.id) ?? (turn?.agent === a.id));
            const activity = activities[a.id];
            const lastSignal = activity?.updated_at ?? turnStartTime;
            const agentLoad = pressure?.agents?.[a.id];
            // Silence plus no measurable process activity is a stall. Silence while CPU or memory
            // is moving is honest heavy-compute time, not labelled frozen.
            const isFrozen = Boolean(
              isWorking && lastSignal && Date.now() - lastSignal > 25_000 && agentLoad !== undefined && agentLoad < 1,
            );
            // A local AI whose server is off cannot answer in any chat.
            const serverOff = isLocalOffline(a);
            const off = serverOff || offHere.includes(a.id);
            const localPosition = localAiPositions.get(a.id);
            return (
              <Fragment key={a.id}>
              {(councilList.local.length > 0 || archivedLocalCount > 0) && index === 0 && councilList.cloud.length > 0 && (
                <div className="council-divider" role="group" aria-label="Cloud AIs">
                  <span className="council-divider-label">Cloud AIs</span>
                </div>
              )}
              {index === councilList.cloud.length && (
                <LocalPowerDivider
                  agents={councilList.local}
                  conversation={current}
                  onChanged={refreshAgentsAfterPower}
                  onError={(e) => setError(e)}
                />
              )}
              <div data-council-member={a.id} style={{ opacity: off ? 0.55 : 1, minWidth: 0 }}>
                <AgentDot
                  agent={a}
                  transfer={a.ollama_tag ? storage.transferFor(a.ollama_tag) : undefined}
                  onSetup={setupAgent}
                  onUpdate={(agent) => setupAgent(agent, "update")}
                  onRetry={retryAgent}
                  onPowerChanged={refreshAgentsAfterPower}
                  conversation={current}
                  onError={(e) => setError(e)}
                  check={checks[a.id]}
                  forecast={forecast}
                  claudeResets={claudeResets}
                  isWorking={isWorking}
                  isFrozen={isFrozen}
                  load={agentLoad}
                  localPriority={localPosition === undefined ? undefined : {
                    position: localPosition,
                    favorite: a.id === localAiFavorite || localPins.some((pin) => pinnedTag(pin.model) === pinnedTag(a.ollama_tag)),
                  }}
                  pickerOpen={openModelPicker === a.id || openAccessPicker === a.id}
                  onControlsClose={() => {
                    setOpenModelPicker(null);
                    setOpenAccessPicker(null);
                    setPickerAnchorRect(null);
                  }}
                  controls={<>
                  {a.update_available && (
                    <button
                      type="button"
                      role="menuitem"
                      className="council-control-action update"
                      disabled={isWorking}
                      onClick={() => void setupAgent(a, "update")}
                      title={isWorking ? `Wait for ${a.name}'s current turn to finish before updating` : `Open the matching publisher updater for ${a.latest_version}`}
                    >
                      <span className="council-control-icon update" aria-hidden="true">{"↑"}</span>
                      <span className="council-control-text">
                        <b>Update CLI</b>
                        <small>{a.version ?? "installed"} → {a.latest_version}</small>
                      </span>
                    </button>
                  )}
                  <button
                    type="button"
                    className="council-control-action power"
                    disabled={!current || serverOff}
                    onClick={() => void toggleOn(a.id)}
                    title={serverOff ? `${a.name} is not running on this computer, so it is off in every chat` : off ? `Start ${a.name} in this chat` : `Stop ${a.name} in this chat: it won't be asked here, even when @mentioned or by auto-continue`}
                    aria-label={serverOff ? `${a.name} is off in this chat` : off ? `Start ${a.name} in this chat` : `Stop ${a.name} in this chat`}
                    style={{ color: off ? "#2e9d4f" : "#d64545" }}
                  >
                    <span className="council-control-icon" aria-hidden="true">{off ? "\u25B6" : "\u25A0"}</span>
                    <span className="council-control-text">
                      <b>{serverOff ? "Off in this chat" : off ? "Start in this chat" : "Stop in this chat"}</b>
                      <small>{serverOff ? (a.local_power === "starting" ? "Still starting" : "Turn this local AI on first") : off ? "Include this AI again" : "Pause without removing it"}</small>
                    </span>
                  </button>

                  <button
                    type="button"
                    className="council-control-action model-picker-btn"
                    onClick={(e) => toggleModelPicker(a.id, e.currentTarget)}
                    title={`Model: ${a.model || "Default"} (click to choose model)`}
                    aria-label={`Model picker for ${a.name}`}
                  >
                    <span className="council-control-icon model" aria-hidden="true">{"\u25C6"}</span>
                    <span className="council-control-text">
                      <b>Model</b>
                      <small>{a.model || "Default model"}</small>
                    </span>
                    <span className="council-control-caret" aria-hidden="true">‹</span>
                  </button>

                  <button
                    type="button"
                    className="council-control-action access-picker-btn"
                    onClick={(e) => toggleAccessPicker(a.id, e.currentTarget)}
                    title={`Access: ${ACCESS_LEVELS.find((l) => l.id === a.access)?.name ?? a.access} (click to choose access level)${a.transport === "api" ? ". API models use command boxes for project actions." : ""}`}
                    aria-label={`Access picker for ${a.name}`}
                  >
                    <span className="council-control-icon access" aria-hidden="true">{"\u25CF"}</span>
                    <span className="council-control-text">
                      <b>Access</b>
                      <small>{ACCESS_LEVELS.find((l) => l.id === a.access)?.name ?? a.access}</small>
                    </span>
                    <span className="council-control-caret" aria-hidden="true">‹</span>
                  </button>

                  {openModelPicker === a.id && pickerAnchorRect &&
                    createPortal(
                      <div
                        className="picker-popover model-popover"
                        style={{
                          position: "fixed",
                          left: pickerAnchorRect.right + 8 + 240 <= window.innerWidth
                            ? pickerAnchorRect.right + 8
                            : Math.max(10, pickerAnchorRect.left - 240),
                          top: Math.max(10, Math.min(pickerAnchorRect.top - 10, window.innerHeight - Math.min(460, window.innerHeight - 20) - 10)),
                          zIndex: 1000,
                          background: "var(--panel, #1e1e24)",
                          border: "1px solid var(--border, #333)",
                          borderRadius: "6px",
                          boxShadow: "0 6px 20px rgba(0,0,0,0.45)",
                          padding: "8px",
                          minWidth: "180px",
                          maxWidth: "240px",
                          maxHeight: "min(460px, calc(100vh - 20px))",
                          overflowY: "auto",
                          display: "flex",
                          flexDirection: "column",
                          gap: "4px",
                          textAlign: "left",
                        }}
                      >
                        <div style={{ fontSize: 11, fontWeight: 600, color: "var(--muted)", paddingBottom: 4, borderBottom: "1px solid var(--border)" }}>
                          Model for {a.name}
                        </div>
                        <button
                          type="button"
                          className="picker-option"
                          onClick={() => void handleSetModel(a.id, null)}
                          style={{
                            display: "flex",
                            alignItems: "center",
                                flexShrink: 0,
                            justifyContent: "space-between",
                            padding: "4px 6px",
                            borderRadius: "4px",
                            fontSize: 12,
                            background: !a.model ? "rgba(59, 130, 246, 0.2)" : "transparent",
                            color: !a.model ? "#60a5fa" : "inherit",
                            border: "none",
                            cursor: "pointer",
                            textAlign: "left",
                          }}
                        >
                          <span>Default model</span>
                          {!a.model && <span>✓</span>}
                        </button>
                        {loadingModels[a.id] ? (
                          <div style={{ fontSize: 11, color: "var(--muted)", padding: "4px 6px" }}>Loading models…</div>
                        ) : (
                          (modelChoices[a.id] ?? []).map((m) => (
                            <button
                              key={m.id}
                              type="button"
                              className="picker-option"
                              onClick={() => void handleSetModel(a.id, m.id)}
                              style={{
                                display: "flex",
                                alignItems: "center",
                                flexShrink: 0,
                                justifyContent: "space-between",
                                padding: "4px 6px",
                                borderRadius: "4px",
                                fontSize: 12,
                                background: a.model === m.id ? "rgba(59, 130, 246, 0.2)" : "transparent",
                                color: a.model === m.id ? "#60a5fa" : "inherit",
                                border: "none",
                                cursor: "pointer",
                                textAlign: "left",
                              }}
                            >
                              <span>{m.name || m.id}</span>
                              {a.model === m.id && <span>✓</span>}
                            </button>
                          ))
                        )}
                      </div>,
                      document.body
                    )}

                  {openAccessPicker === a.id && pickerAnchorRect &&
                    createPortal(
                      <div
                        className="picker-popover access-popover"
                        style={{
                          position: "fixed",
                          left: pickerAnchorRect.right + 8 + 260 <= window.innerWidth
                            ? pickerAnchorRect.right + 8
                            : Math.max(10, pickerAnchorRect.left - 260),
                          top: Math.max(10, Math.min(pickerAnchorRect.top - 20, window.innerHeight - 300)),
                          zIndex: 1000,
                          background: "var(--panel, #1e1e24)",
                          border: "1px solid var(--border, #333)",
                          borderRadius: "6px",
                          boxShadow: "0 6px 20px rgba(0,0,0,0.45)",
                          padding: "8px",
                          minWidth: "200px",
                          maxWidth: "260px",
                          display: "flex",
                          flexDirection: "column",
                          gap: "4px",
                          textAlign: "left",
                        }}
                      >
                        <div style={{ fontSize: 11, fontWeight: 600, color: "var(--muted)", paddingBottom: 4, borderBottom: "1px solid var(--border)" }}>
                          Access level for {a.name}
                        </div>
                        {ACCESS_LEVELS.map((lvl) => {
                          const active = a.access === lvl.id;
                          return (
                            <button
                              key={lvl.id}
                              type="button"
                              className="picker-option"
                              onClick={() => {
                                setOpenAccessPicker(null);
                                setPickerAnchorRect(null);
                                void changeAccess(a, lvl.id);
                              }}
                              title={lvl.note}
                              style={{
                                display: "flex",
                                flexDirection: "column",
                                alignItems: "flex-start",
                                padding: "4px 6px",
                                borderRadius: "4px",
                                background: active ? "rgba(34, 197, 94, 0.2)" : "transparent",
                                color: active ? "#4ade80" : "inherit",
                                border: "none",
                                cursor: "pointer",
                                textAlign: "left",
                              }}
                            >
                              <div style={{ display: "flex", width: "100%", justifyContent: "space-between", alignItems: "center" }}>
                                <span style={{ fontWeight: active ? 600 : 400, fontSize: 12 }}>{lvl.name}</span>
                                {active && <span style={{ fontSize: 12 }}>✓</span>}
                              </div>
                              <span style={{ fontSize: 10, color: "var(--muted)", lineHeight: 1.2 }}>{lvl.note}</span>
                            </button>
                          );
                        })}
                      </div>,
                      document.body
                    )}
                  </>}
                />
              </div>
              </Fragment>
            );
          })}
          <ArchivedLocals items={regularArchives} divider={!councilList.local.length} recover={storage.recover} transferFor={storage.transferFor} />
          {pendingPins.length > 0 && !councilList.local.length && !archivedLocalCount &&
            <div className="council-divider"><span className="council-divider-label">Local AIs</span></div>}
          {pendingPins.map((pin) => <button type="button" key={pin.model} className="model-storage-card pinned-local-model"
            title={pin.model + " · Check model fit and storage"} onClick={() => setShowLocalAiPreferences(true)}>
            <strong><span className="agent-favorite-star" role="img" aria-label="Starred local model">★</span> {pin.name}
              <TransferMark state={storage.transferFor(pin.model)} /></strong>
            <small className="muted">Pending setup · Check fit</small>
          </button>)}
          </div>
          <RedTeamSection agents={agents} archives={councilList.archived} recover={storage.recover} move={storage.move}
            pilots={pilots} openHarness={setHarnessPanel}
            transferFor={storage.transferFor}
            conversation={current} onChanged={refreshAgentsAfterPower} onError={setError} />
          <CouncilSection kind="blue-team" label="Blue Team AI"
            count={bluePilots(councilList.blueTeam).filter(blueReady).length + " ready"}>
            <BlueTeamContents agents={councilList.blueTeam} archives={councilList.archived} recover={storage.recover}
              transferFor={storage.transferFor}
              conversation={current} onChanged={refreshAgentsAfterPower} onError={setError} busy={busy}
              onRun={async (id, prompt) => {
                const reviewer = councilList.blueTeam.find((a) => a.id === id);
                if (!current || current !== currentRef.current || busy || !reviewer || !blueReady(reviewer) || !readyInChat(reviewer)) {
                  throw new Error("Choose a ready Blue Team model enabled in this chat.");
                }
                ownSendRef.current = true;
                try {
                  showSentMessage(await api.send(current, prompt, [id], 1, false, [], false));
                } catch (e) {
                  ownSendRef.current = false;
                  throw e;
                }
              }} />
          </CouncilSection>
          {linkedCouncil.length > 0 && <CouncilSection key={current} kind="linked-council" label="Linked Council" count={linkedCouncil.length}>
            {linkedCouncil.map(({ node, agent, computer }) => {
              const state = linkedSwitches.find((item) => item.node === node && item.agent === agent);
              const pending = state?.applied === null && !state.needs_new_request;
              const active = switchingLinked === `${node}/${agent}`;
              return <div key={`${node}/${agent}`} className="linked-council-row">
                <div>{senderName(agent, agents)} <small className="muted">({computer})</small></div>
                <div className="linked-council-actions">
                  {pending ? <>
                    <small>Waiting for {state.on ? "Start" : "Stop"} confirmation</small>
                    <button className="btn small-btn" type="button" disabled={active} onClick={() => void switchLinkedAi(node, agent, state.on)}>Retry</button>
                    {state.on && <button className="btn small-btn" type="button" disabled={active} onClick={() => void switchLinkedAi(node, agent, false)}>Stop</button>}
                  </> : <>
                    <small className={state ? "muted" : "visually-hidden"}>{state?.needs_new_request ? "Pairing changed. Choose a new switch." : state ? state.applied ? `${state.on ? "Start" : "Stop"} confirmed` : "Switch declined" : "Chat switch unknown"}</small>
                    <button className="btn small-btn" type="button" disabled={active} onClick={() => void switchLinkedAi(node, agent, false)} aria-label={`Stop ${agent} on ${computer} in this chat`}>Stop</button>
                    <button className="btn small-btn" type="button" disabled={active} onClick={() => void switchLinkedAi(node, agent, true)} aria-label={`Start ${agent} on ${computer} in this chat`}>Start</button>
                  </>}
                </div>
              </div>;
            })}
          </CouncilSection>}
          <CouncilSection kind="harness-list" label="Harnesses" count={harnesses.length}
            action={<button type="button" className="link" aria-haspopup="dialog" onClick={() => setHarnessPanel("")}>＋ Add</button>}>
            <div role="list" aria-label="Built-in harnesses">{harnessRow(harnesses[0])}</div>
            {harnesses.length > 1 && <div ref={harnessRows} className="harness-rows" role="list" aria-label="Saved harnesses">
              {harnesses.slice(1).map(harnessRow)}
            </div>}
          </CouncilSection>
          <div className="council-links">
          {council && (
            <button
              type="button"
              className="link local-ai-preferences-trigger"
              ref={localAiPreferencesTrigger}
              disabled={!council}
              aria-haspopup="dialog"
              onClick={() => setShowLocalAiPreferences(true)}
            >
              Local AIs
            </button>
          )}
          <button type="button" className="link" aria-haspopup="dialog" onClick={() => setShowAgentRoster(true)}>
            Agent Roster
          </button>
          <FeatureSlot name="council-links" />
          </div>
        </div>
        <div className="sidebar-foot">
        <SystemStatusBox pressure={pressure} wifi={wifi} names={agentNames} linkStatus={linkStatus} />
        {prefs.backdrop.enabled && (
          <button type="button" className="btn ghost small-btn" title="Cycle the performance backdrop (Ctrl+Shift+M)"
            onClick={cycleBackdrop}>{backdropModes[prefs.backdrop.mode]}</button>
        )}
        <FeatureSlot name="sidebar-foot" />
        <div className="sidebar-actions">
          <button className="btn ghost" ref={addTrigger} onClick={() => setAddPanel("choose")} aria-haspopup="dialog" aria-label="Add an AI, device or harness">
            Add
          </button>
          <button
            title="Run installed optional workflows through the council"
            className="btn ghost"
            onClick={() => setShowModules(true)}
            aria-haspopup="dialog"
          >
            Modules
          </button>
          <button
            title="Theme, default folder, access level, shared memory, terminal command and updates"
            className="btn ghost"
            onClick={() => {
              setShowSettings(true);
              api.cliStatus().then(setCli).catch(() => undefined);
              api.getMemory().then((m) => {
                setMemoryText(m);
                setMemoryDirty(false);
              });
            }}
          >
            Settings
          </button>
        </div>
        </div>
      </aside>

      <main
        className={`main ${wallpaper && prefs.bingWallpaper && !prefs.backdrop.enabled ? "has-wallpaper" : ""}`}
        style={wallpaper && prefs.bingWallpaper ? ({ "--bing-wallpaper": `url(${wallpaper.data_url})` } as React.CSSProperties) : undefined}
      >
        <FullScreenControls />
        <header className="topbar">
          <MenuReturn menu={sideMenu} />
          <div className="title-block">
            {meta
              ? <ConversationTitle key={meta.id} title={meta.title} rename={(title) => void saveTitle(meta.id, title)} />
              : <h1>Consilium</h1>}
            <div className="workspace">
              {meta?.workspace ? (
                <>
                  <span className="folder" title={meta.workspace}>
                    <b>{folderName(meta.workspace)}</b>
                  </span>
                  <button title="Pick a different project folder for this conversation" className="link" onClick={chooseFolder}>change</button>
                  <button title="Return to the default folder or this chat’s own files" className="link" onClick={clearFolder}>remove</button>
                </>
              ) : council?.default_workspace ? (
                <>
                  <span className="folder" title={council.default_workspace}>
                    <b>{folderName(council.default_workspace)}</b> (default)
                  </span>
                  <button title="Pick a different project folder for this conversation" className="link" onClick={chooseFolder}>use another folder</button>
                </>
              ) : (
                <>
                  {projectWorkspaceRoot && <span className="folder" title={projectWorkspaceRoot}>Chat files</span>}
                  <button className="link" onClick={chooseFolder} title="Let the AIs work in a folder, according to each one's access">
                    + Add project folder
                  </button>
                </>
              )}
              <ProjectVersions workspace={council?.default_workspace ?? meta?.workspace ?? null} />
              <CiBadge workspace={meta?.workspace ?? council?.default_workspace ?? null} />
            </div>
          </div>
          <div className="topbar-actions">
            <div className="topbar-status">
              {Object.values(reconnectSync).map((status) => (
                <span
                  key={status.node}
                  className={`reconnect-sync reconnect-sync-${status.phase}`}
                  title={status.detail}
                  role="status"
                >
                  <span className="reconnect-sync-icon" aria-hidden="true">{status.phase === "failed" ? "!" : status.phase === "waiting" ? "…" : "↻"}</span>
                  <span>{status.peer}: {status.phase === "syncing" ? "Syncing…" : status.phase === "slow" ? "Still syncing…" : status.phase === "waiting" ? "Waiting to reconnect" : status.phase === "complete" ? "Sync complete" : "Sync failed"}</span>
                </span>
              ))}
              {repository && <ReleaseBuildBadge key={repository} repository={repository}
                onFinished={() => void checkForUpdate(true, updateHooks).then(setUpdate).catch(() => undefined)} />}
              <MessagingIndicator />
              <LinkIndicator onConnectedCount={prefs.backdrop.enabled && prefs.backdrop.mode === "rain" ? setMeshPeers : undefined} onStatus={setLinkStatus} />
              {wallpaper && prefs.bingWallpaper && wallpaper.title && (
                <span
                  className="wallpaper-pill"
                  title={wallpaper.copyright ? `${wallpaper.title} (${wallpaper.copyright})` : wallpaper.title}
                >
                  🖼️
                </span>
              )}
              <FeatureSlot name="topbar-status" />
              <button
                className="link hover-faint palette-key"
                onClick={() => {
                  setPaletteQuery("");
                  setPaletteIndex(0);
                  setShowPalette(true);
                }}
                title={`Open command palette (${paletteKeyWords})`}
              >
                {paletteKey}
              </button>
            </div>
            <div className={`topbar-tools collapsible-toolbar${auditOpen || repoOpen || branchesOpen ? " has-on" : ""}`}>
              <span className="toolbar-handle" aria-hidden="true" title="More actions: hover, or press Tab to reach them">&#8943;</span>
              <button
                title="Ask every AI for a concise report of completed work, current work, blockers, uncommitted changes and next step"
                className="btn ghost status-request compact-action"
                onClick={requestStatus}
                disabled={!current || !members.length || requestingStatus}
                aria-label={requestingStatus ? "Requesting status from every AI" : "Request status from every AI"}
              >
                <span className="topbar-action-icon" aria-hidden="true">{requestingStatus ? "…" : "↻"}</span>
                <span className="topbar-action-label">{requestingStatus ? "Requesting…" : "Status"}</span>
              </button>
              <button
                title="Restart Consilium on this computer or linked computers"
                className="btn ghost compact-action restart-action"
                onClick={openRestartModal}
                aria-label="Restart Consilium"
              >
                <span className="topbar-action-icon" aria-hidden="true">⟳</span>
                <span className="topbar-action-label">Restart</span>
              </button>
              <FullScreenButton />
              <button
                title="Open the audit log: every approval, request, update, council change, phone message and error, newest first"
                className={`btn ghost compact-action ${auditOpen ? "on" : ""}`}
                onClick={() => setAuditOpen((o) => !o)}
                disabled={!current}
                aria-label="Open audit log"
              >
                <span className="topbar-action-icon" aria-hidden="true">≡</span>
                <span className="topbar-action-label">Audit</span>
              </button>
              <button
                title="Inspect a GitHub repo: a sandboxed copy that runs none of its code, then a report"
                className={`btn ghost compact-action ${repoOpen ? "on" : ""}`}
                onClick={() => setRepoOpen((o) => !o)}
                aria-label="Inspect a GitHub repository"
              >
                <span className="topbar-action-icon repo-icon" aria-hidden="true">&lt;/&gt;</span>
                <span className="topbar-action-label">Repos</span>
              </button>
              <button
                title="Review, merge or discard isolated copies made by Full-capacity AIs"
                className={`btn ghost compact-action ${branchesOpen ? "on" : ""}`}
                onClick={() => setBranchesOpen((o) => !o)}
                aria-label="AI Branches and Worktrees"
              >
                <span className="topbar-action-icon" aria-hidden="true">⑂</span>
                <span className="topbar-action-label">Branches</span>
              </button>
              <FeatureSlot name="topbar-tools" />
              <button
                title="Copy the whole conversation to the clipboard as Markdown"
                className="btn ghost compact-action"
                onClick={exportCurrent}
                disabled={!events.length}
                aria-label="Copy conversation as Markdown"
              >
                <span className="topbar-action-icon" aria-hidden="true">⧉</span>
                <span className="topbar-action-label">Copy</span>
              </button>
              <button
                title="Delete this conversation permanently"
                className="btn ghost danger compact-action"
                onClick={deleteCurrent}
                aria-label="Delete conversation permanently"
              >
                <span className="topbar-action-icon" aria-hidden="true">⌫</span>
                <span className="topbar-action-label">Delete</span>
              </button>
            </div>
          </div>
        </header>

        {auditOpen && <AuditDrawer events={events} names={agentNames} conversation={current} link={linkStatus} onClose={() => setAuditOpen(false)} />}
        {branchesOpen && (
          <BranchesDrawer
            conversation={current}
            agents={members}
            onClose={() => setBranchesOpen(false)}
          />
        )}
        {repoOpen && (
          <RepoDrawer
            onClose={() => setRepoOpen(false)}
            onAsk={(text) => {
              offerDraft(text);
              setRepoOpen(false);
            }}
          />
        )}
        <FeatureDrawers />
        <div className="task-float-anchor" style={projectWorkspaceVisible
          ? ({ "--beside-workspace": `${100 - projectWorkspace.layout.chatPercent}%` } as CSSProperties)
          : undefined}>
          <TaskBoardPanel
            key={current}
            conversation={current}
            people={[{ id: "human", name: "You" }, ...members.map((m) => ({ id: m.id, name: m.name }))]}
          />
        </div>
        {autoRunAsk && (
          <div
            className={`autorun-overlay${autoRunPlace ? " from-button" : ""}`}
            role="dialog"
            aria-modal="true"
            style={autoRunPlace ? ({
              "--autorun-right": `${autoRunPlace.right}px`,
              "--autorun-bottom": `${autoRunPlace.bottom}px`,
              "--autorun-room": `${autoRunPlace.maxHeight}px`,
              "--autorun-link": `${autoRunPlace.link ?? 0}px`,
            } as CSSProperties) : undefined}
          >
            <div className={`autorun-root${autoRunPlace && autoRunPlace.link !== null ? " linked" : ""}`}>
            <div className="autorun-dialog">
              <h3>{chatAutoRun ? "Auto-run and auto-approve settings" : "Turn on Auto-run and auto-approve?"}</h3>
              <p>
                In chats this computer owns, eligible cloud command boxes can run automatically, including commands that delete files or rewrite Git history.
                Software installs outside the project and administrator actions wait for review.
                For active local AIs, risky commands, Git pushes and branch switches also wait for review.
              </p>
              <p>
                Turn on Auto-run on the computer that owns the chat to approve ordinary cloud AI requests here and on connected computers.
                Auto-continue can stay off. Reviews of local AI proposals still need Auto-continue. Human-only, installation and administrator requests need your approval.
              </p>
              <p>
                In linked chats, Full capacity lets eligible command boxes run on the computer that wrote them. After restart, recent boxes posted under that computer’s current folder grant can resume there.
              </p>
              {autoRunProject ? (
                <label className="toggle">
                  <input
                    type="checkbox"
                    checked={autoRunAsk.fullCapacityWorkspace === autoRunProject}
                    onChange={(e) => setAutoRunAsk({ ...autoRunAsk, fullCapacityWorkspace: e.target.checked ? autoRunProject : undefined })}
                  />
                  <span>
                    Full capacity for this chat
                    <small>Give this chat's AIs unrestricted file and shell access on this computer, starting in {autoRunProject}.</small>
                    <small>Open this chat on a linked computer to select its project folder and grant access there.</small>
                  </span>
                </label>
              ) : (
                <p>
                  Full capacity requires a project folder for this chat on this computer.
                  Each linked computer needs its own approval.{" "}
                  <button type="button" className="link choose-project" onClick={() => {
                    setAutoRunAsk(null);
                    void chooseFolder();
                  }}>Choose project folder</button>
                  {" "}Then reopen Auto-run to review access.
                </p>
              )}
              <p>
                Anything that reaches this chat can propose a command, such as a pasted log or a web page an AI
                reads, and eligible commands can run without you seeing them first. Only this chat is affected: every new chat
                starts with auto-run off. Turn it off any time with the red Auto-run button above the message box.
              </p>
              <div className="autorun-buttons">
                <button type="button" className="btn deny" onClick={() => setAutoRunAsk(null)}>Cancel</button>
                <button type="button" className="btn approve" onClick={confirmAutoRun}>
                  {chatAutoRun ? "Save" : autoRunAsk.eventId !== undefined ? "Turn on and run this box" : "Turn on auto-run"}
                </button>
              </div>
            </div>
            </div>
          </div>
        )}
        <div
          ref={projectShellRef}
          className={`conversation-shell${projectWorkspaceVisible ? " with-project-workspace" : ""}`}
          style={projectWorkspaceVisible
            ? ({ "--workspace-chat-width": `${projectWorkspace.layout.chatPercent}%` } as CSSProperties)
            : undefined}
        >
        {projectWorkspaceMounted && current && (
          <>
            <WindowBridgeContext.Provider value={windowBridge}>
              <ProjectWorkspacePanel
                conversation={current}
                root={projectWorkspaceRoot}
                layout={projectWorkspace.layout}
                agents={agents}
                eco={adaptiveMode === "eco"}
                hidden={!projectWorkspaceVisible}
                update={projectWorkspace.update}
                openFile={() => void openProjectWorkspace()}
              />
            </WindowBridgeContext.Provider>
            {projectWorkspaceVisible && <div
              className="project-workspace-splitter"
              role="separator"
              aria-label="Resize Project Workspace and chat"
              aria-orientation="vertical"
              aria-valuemin={28}
              aria-valuemax={72}
              aria-valuenow={Math.round(projectWorkspace.layout.chatPercent)}
              tabIndex={0}
              onPointerDown={beginProjectWorkspaceResize}
              onKeyDown={(event) => {
                const direction = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
                if (!direction) return;
                event.preventDefault();
                projectWorkspace.update((layout) => ({
                  ...layout,
                  chatPercent: Math.max(28, Math.min(72, layout.chatPercent + direction * 2)),
                }));
              }}
            />}
          </>
        )}
        <WorkspaceCardOpen.Provider value={projectWorkspace.openCard}>
        <section className="chat-column" aria-label="Conversation and Explainability">
        <StatusDock events={events} nameOf={(sender) => senderName(sender, agents)}
          onSay={(text) => { offerDraft(text); draftBox.current?.focus(); }} />
        <WidgetStage />
        <section className="messages" ref={messagesRef} onScroll={onMessagesScroll}>
          {!events.length && (
            <div className="empty">
              <img src="/icon.png" alt="" />
              <h2>Convene the council</h2>
              <p>
                Ask {members.map((m) => m.name).join(" and ") || "the council"} together. Pick who answers below, or switch to{" "}
                <b>Discuss</b> to let them work it out between themselves for a few rounds. Address someone directly with{" "}
                {members.map((m) => (
                  <span key={m.id}>
                    <code>@{m.id}</code>{" "}
                  </span>
                ))}
                or <code>@all</code>.
              </p>
              {agents.length > 0 && notReady.length > 0 && (
                <div className="setup-card">
                  <b>{notReady.map((a) => a.name).join(" and ")} {notReady.length > 1 ? "need" : "needs"} setting up.</b>
                  <span className="muted small">
                    A terminal window opens with the official {notReady.length > 1 ? "commands" : "command"}; press Enter to
                    run, and sign in with your own account in the browser. Consilium never sees your password.
                  </span>
                  <button title="Install and sign in to the AIs that aren't ready yet" className="btn primary" onClick={setupAll}>
                    Set up AIs
                  </button>
                </div>
              )}
            </div>
          )}
          {windowStart > 0 && (
            <div className="earlier-messages">
              <button
                type="button"
                className="btn small-btn"
                onClick={showEarlier}
                title="Long conversations open on their newest messages so the window stays fast. Nothing is deleted."
              >
                Show earlier messages
              </button>
              <span className="muted small">{num(windowStart)} earlier {windowStart === 1 ? "entry is" : "entries are"} not drawn</span>
            </div>
          )}
          {visibleEvents.map((e) => e.kind === "seen" ? null : (
            <TranscriptRow key={e.id} e={e} agents={agents} current={current}
              cardArrivals={cardArrivals} transferArrivals={transferArrivals} cardReveal={cardReveal} cardWriting={cardWriting}
              netrunnerReveal={netrunnerReveal} readyForArrival={readyForArrival}
              armed={armedDelete === e.id} seen={seenByMessage.get(e.id) ?? NO_RECEIPTS}
              ownership={busy ? ownershipByMessage.get(e.id) : undefined} transfers={transfersByEvent.get(e.id)}
              original={receiptSources.get(e.id)} answered={answered} decidingRequests={decidingRequests}
              autoApprovalKeys={autoApprovalKeys} autoApproves={autoReviews}
              commandActions={commandActions} controlActions={controlActions}
              decide={rowDecide} respondToRequest={rowRespond} replyTo={replyTo} deleteMessage={rowDelete}
              bringIn={rowBringIn} setError={setError} />
          ))}
          {current && <LiveDrafts key={current} conversation={current} agents={agents} colorOf={participantColor} />}
          {awayFromLatest && (
            <div className="jump-latest-wrap">
              <button type="button" className="jump-latest" onClick={scrollToLatest} title="Jump to the newest message" aria-label="Jump to the newest message">
                {"\u2193"}
                {unseen > 0 ? ` ${unseen} new` : ""}
              </button>
            </div>
          )}
        </section>

        <div ref={thinkingSlotRef} className={`thinking-slot${hasReportedProgress ? " has-workers" : ""}`}>
          {hasProgress && (
            <div className={`thinking ${busy && turn?.agent ? `from-${turn.agent}` : ""}`}
              style={leadActivityColor ? ({ "--activity": leadActivityColor } as CSSProperties) : undefined}>
              <span className="pulse" aria-hidden="true" />
              <ActivityFeed key={current} lines={activityLines}
                round={busy && turn && turn.rounds > 1 ? `round ${turn.round} of ${turn.rounds}` : null} />
            </div>
          )}
        </div>

        <footer className={`composer ${dropping ? "dropping" : ""}`}>
          {error && (
            <div className="error" onClick={() => setError(null)}>
              {error}
            </div>
          )}
          <StoppedNote state={stopState} busy={busy} />
          {pendingItems.length > 0 && (council?.auto_run_commands || chatAutoRunFor === current) && (
            <RequestTray
              key={current ?? ""}
              items={pendingItems}
              index={trayIndex}
              agents={agents}
              answered={answered}
              deciding={decidingRequests}
              decide={decide}
              respond={respondToRequest}
              commands={commandActions}
              controls={controlActions}
              onFocus={focusTray}
              onShow={showInChat}
              onToolReview={(review) => { inbox.refresh(); setShowInbox(review); }}
              autoRun={autoRunOn}
              autoApprovalKeys={autoApprovalKeys}
              autoApproves={autoReviews}
              arrivals={cardArrivals}
              reveal={cardReveal}
              writing={cardWriting}
              netrunner={netrunnerReveal}
            />
          )}
          <div className={`composer-controls collapsible-ask composer-feature-bar${askChips.some((a) => targets.includes(a.id)) ? " has-on" : ""}`}>
            <span className="section-label">Ask</span>
            {askChips.map((a) => (
              <label
                key={a.id}
                className={`chip chip-${a.id} ${targets.includes(a.id) ? "on" : ""}${isExhausted(a) ? " chip-exhausted" : ""}`}
                title={isExhausted(a)
                  ? `${a.name} is out of usage, so it's switched off until its limit resets. Click to ask it anyway.`
                  : undefined}
              >
                <input type="checkbox" checked={targets.includes(a.id)} onChange={() => toggleTarget(a.id)} />
                {a.name}
                {!readyIds.has(a.id) && <span className="chip-warn" title={a.hint}>!</span>}
              </label>
            ))}
            <span className="spacer" />
            {(prefs.showComposerTools || totalUnanswered > 0) && (
              <button
                type="button"
                className="btn small respond-request"
                disabled={totalUnanswered === 0}
                onClick={jumpToNextRequest}
                title={totalUnanswered ? `Scroll to the next request or command waiting for you in the chat (${totalUnanswered} waiting); press again for the one after` : "No unanswered requests"}
              >
                Next request{totalUnanswered > 0 ? ` · ${totalUnanswered}` : ""}
              </button>
            )}
            {current && (
              <button type="button" className={`btn small-btn mission-open${runningMission ? " on" : ""}`} onClick={() => setShowMission(true)}
                title={runningMission ? runningMission.goal : "Give the council one job and come back to a report of what is proved and what is not"}>
                {runningMission ? `Mission: ${missionStatus(runningMission, { busy, waiting: waitingHere }).text}` : "Mission"}
              </button>
            )}
            {shiftButton(night.view) && (
              <button type="button" className={`btn small-btn mission-open${night.view?.running ? " on" : ""}`} onClick={() => setShowNight(true)}
                title="What the council did and does while you are away">{shiftButton(night.view)}</button>
            )}
            {current && (
              <button type="button" className={`btn small-btn workspace-toggle${projectWorkspaceVisible ? " on" : ""}`}
                aria-pressed={projectWorkspaceVisible} onClick={() => projectWorkspace.update(toggleWorkspace)}
                title={projectWorkspaceVisible
                  ? "Close the workspace; what is open in it stays ready"
                  : "Open the workspace beside the chat: project files, web pages, maps and windows the AIs build"}>
                Workspace{projectWorkspace.layout.panes.length > 0 ? ` (${projectWorkspace.layout.panes.length})` : ""}
              </button>
            )}
            <ResearchMenu
              agents={agents}
              conversations={conversations}
              current={current}
              workspace={meta?.workspace ?? null}
              ready={agents.length > 0 && conversations.length > 0}
              send={(conversation, text, to) => {
                if (conversation === currentRef.current) ownSendRef.current = true;
                return api.send(conversation, text, to, 1).then((sent) => {
                  showSentMessage(sent);
                  return sent?.id;
                });
              }}
              onOpenMessage={openSearchResult}
            />
            <FeatureSlot name="composer-actions" />
            <button
              ref={featureRequestTrigger}
              type="button"
              className="btn small add-feature"
              onClick={() => {
                setFeatureRequestError("");
                setShowFeatureRequest(true);
              }}
              title="Describe a new button or feature and send it to the council to build"
              aria-haspopup="dialog"
              aria-label="Add Button/Feature"
            >
              <span aria-hidden="true">＋</span> <span className="roomy">Add Button/</span>Feature
            </button>
            <UpdateMenu
              workspace={meta?.workspace ?? council?.default_workspace ?? null}
              accountWorkspace={council?.default_workspace ?? meta?.workspace ?? null}
              canAsk={Boolean(current && members.length)}
              onFocusProjects={focusProjects}
              onRequestConsiliumUpdate={() => void requestUpdate()}
              onUpdateAll={updateAllProjects}
            >
            <button
              type="button"
              className={`btn small update-control update-control-${oneUpdate.tone}`}
              disabled={!oneUpdate.action || requestingUpdate}
              onClick={() => void useOneUpdate()}
              title={!repository && oneUpdate.action === "check" ? "Choose your GitHub repository for updates" : oneUpdate.title}
            >
              <UpdateEmblem phase={oneUpdate.emblem} version={downloadingVersion} />
              <span>{oneUpdate.label}</span>
            </button>
            </UpdateMenu>
            {current && chatAutoRun && (
              <button
                type="button"
                className="btn small"
                onClick={(event) => {
                  const button = event.currentTarget.getBoundingClientRect();
                  setAutoRunAsk({
                    anchor: { right: button.right, top: button.top },
                    fullCapacityWorkspace: chatFullCapacity ? autoRunProject ?? undefined : undefined,
                  });
                }}
                title="Change this chat's Full capacity setting"
              >
                {chatFullCapacity ? "Full capacity on" : "Auto-run settings"}
              </button>
            )}
            {current && chatAutoRun && (
              <button
                type="button"
                className="btn small autorun-toggle"
                aria-pressed={true}
                onClick={stopAutoRun}
                title={ownsChat
                  ? "Auto-run and auto-approve are on for ordinary cloud AI requests. Click to turn them off."
                  : "The computer that owns this chat handles request approvals. Click to turn off Auto-run here."}
              >
                {ownsChat ? "Auto-run / auto-approve on · stop" : "Auto-run on here · stop"}
              </button>
            )}
            {current && !chatAutoRun && chatAutoRunFor === current && (
              <button
                type="button"
                className="btn small autorun-off"
                aria-pressed={false}
                onClick={(event) => {
                  const button = event.currentTarget.getBoundingClientRect();
                  setAutoRunAsk({ anchor: { right: button.right, top: button.top } });
                }}
                title="Auto-run is off in this chat. Click to turn on automatic eligible commands and ordinary request approvals, after a warning. Local risky commands, Git publishing and branch switches still wait for review."
              >
                Auto-run / auto-approve off · turn on
              </button>
            )}
            {prefs.showComposerTools && (
              <>
                <label className={`chip ${discuss ? "on" : ""}`} title="Let the AIs respond to each other for several rounds">
                  <input type="checkbox" checked={discuss} onChange={(e) => toggleDiscuss(e.target.checked)} />
                  Discuss
                </label>
                {discuss && (
                  <label className="rounds">
                    rounds
                    <input
                      type="number"
                      min={2}
                      max={8}
                      value={rounds}
                      onChange={(e) => setRounds(Math.max(2, Math.min(8, Number(e.target.value) || 2)))}
                    />
                  </label>
                )}
              </>
            )}
          </div>
          {(pending.length > 0 || readingClipboard) && (
            <div className="attachments pending">
              {readingClipboard && (
                <span className="attachment">
                  <span role="status">{savingClipboard ? "Saving clipboard image…" : "Attaching clipboard image…"}</span>
                  {!savingClipboard && <button className="link" onClick={discardClipboardRead} aria-label="Cancel clipboard attachment">×</button>}
                </span>
              )}
              {pending.map((a) => (
                <span key={a.path} className="attachment" title={a.kind === "text" ? "The AIs read its text" : a.kind === "image" || a.kind === "pdf" ? "AIs that can open it look at it" : "AIs with access can open it"}>
                  {attachmentIcon(a.kind)} {a.name} <small>{fileSize(a.size)}</small>
                  <button className="link" onClick={() => setPending((p) => p.filter((x) => x.path !== a.path))} title="Remove" aria-label={`Remove ${a.name}`}>
                    ×
                  </button>
                </span>
              ))}
            </div>
          )}
          <VoicePackPrompt onSettings={() => setShowSettings(true)} />
          {voice && (
            <div className={`voice-bar ${speaking ? "voice-speaking" : "voice-listening"}`}>
              {(!speaking || interrupting) && <VoiceVisualizer active={voice} eco={adaptiveMode === "eco"} />}
              {speaking && interrupting ? (
                <span className="voice-heard">
                  {heard || "Paused. Listening…"} <em>(reading carries on in 5 seconds if you say nothing)</em>
                </span>
              ) : speaking ? (
                <>
                  <span>Reading {speakingName ? `${speakingName}’s` : "the"} reply aloud…</span>
                  <button title="Stop reading this reply aloud and move on to the next" className="btn small" onClick={() => speakerRef.current?.skip()}>
                    Skip
                  </button>
                </>
              ) : canListen ? (
                <LocalDictationStatus dictation={dictation} heard={heard} />
              ) : (
                <span>
                  Speech recognition isn't available in this window. {dictationHint}, then Enter to send.
                </span>
              )}
              {!canSpeak && <span className="voice-warn">Read-aloud isn't available on this system.</span>}
              <div className="voice-agents" aria-label="Each AI's voice and status" aria-live="polite">
                {members.map((a) => {
                  const isWorking = busy && thinkingIds.includes(a.id);
                  const activity = isWorking ? activities[a.id] : undefined;
                  const lastSignal = activity?.updated_at ?? turnStartTime;
                  const load = pressure?.agents?.[a.id];
                  const stalled = Boolean(isWorking && lastSignal && Date.now() - lastSignal > 25_000 && load !== undefined && load < 1);
                  const queuedAt = speakQueue.indexOf(a.id);
                  const [mode, status] =
                    speakingAgent === a.id
                      ? (["speaking", "Speaking"] as const)
                      : stalled
                      ? (["stalled", "Stalled"] as const)
                      : isWorking
                      ? (["working", activity ? activity.label : "Initializing…"] as const)
                      : queuedAt >= 0
                      ? (["queued", queuedAt === 0 ? "Up next" : `Speaks ${ordinal(queuedAt + 2)}`] as const)
                      : readyIds.has(a.id)
                      ? (["idle", "Ready"] as const)
                      : (["off", "Unavailable"] as const);
                  return (
                    <AgentVoiceMeter
                      key={a.id}
                      id={a.id}
                      name={a.name}
                      mode={mode}
                      status={status}
                      detail={activity?.detail}
                      playback={playbackSpectrum}
                      eco={adaptiveMode === "eco"}
                    />
                  );
                })}
              </div>
            </div>
          )}
          {prefs.showComposerTools && <PersonaChips value={persona} onChange={setPersona} />}
          <div className="composer-row">
            <DraftBox
              ref={draftBox}
              initial={IN_APP ? RESUME?.draft ?? BACK?.draft ?? "" : demoDraft}
              onEmptyChange={setDraftEmpty}
              onSend={() => sendRef.current()}
              onPasteFiles={(files) => void attachPastedRef.current(files)}
            />
            <div className="send-buttons">
              <div className="composer-input-tools">
                <button className="btn ghost" onClick={attachPicked} title="Attach files: documents, Word files, pictures, PDFs, code" aria-label="Attach files">
                  📎
                </button>
                <button
                  type="button"
                  className={`btn ghost voice-toggle ${voice ? "on" : ""}`}
                  onClick={() => void switchVoice(!voice)}
                  disabled={!current}
                  aria-label="Voice chat"
                  aria-pressed={voice}
                  title={voice ? "Switch to text chat" : "Switch to voice chat"}
                >
                  <span aria-hidden="true">🎙️</span>
                </button>
                <button className="btn ghost" onClick={attachClipboardImage} disabled={!current || readingClipboard}
                  title="Attach a copied screenshot or image from the clipboard" aria-label="Attach clipboard image">
                  📋
                </button>
              </div>
              <StopButton
                state={stopState}
                busy={busy}
                stop={(everywhere) => {
                  speakerRef.current?.stop();
                  return stopChat(everywhere);
                }}
                onError={(e) => setError(String(e))}
              />
              <button
                className="btn primary"
                onClick={() => void send()}
                disabled={readingClipboard || (draftEmpty && !pending.length)}
                title={busy ? "Add this to the discussion; the AIs read it without being interrupted (Enter)" : "Send (Enter)"}
              >
                Send
              </button>
            </div>
          </div>
        </footer>
        </section>
        </WorkspaceCardOpen.Provider>
        </div>
      </main>

      {showModules && (
        <Suspense fallback={null}>
          <ModulesPanel conversation={current} launch={launchModule} close={() => setShowModules(false)} />
        </Suspense>
      )}
      {(addPanel === "harness" || harnessPanel !== null) && (
        <Suspense fallback={null}>
          <CouncilHarnesses pilots={pilots} save={saveHarnesses}
            versionMark={switchBladeMark} switchBladeUpdates={switchBladeUpdates}
            switchBladePilots={switchBladePilots} pausedPilots={offHere} exhausted={isExhausted}
            prepareSwitchBladePilot={prepareSwitchBladePilot} refreshPilots={refreshAgentsAfterPower}
            mirrored={newLocalHarnessChat}
            initial={harnessPanel ?? ""} conversation={current} busy={busy}
            workspace={newLocalHarnessChat ? council?.default_workspace ?? null : projectWorkspaceRoot}
            launch={launchHarness}
            back={addPanel === "harness" ? () => setAddPanel("choose") : undefined}
            close={addPanel === "harness" ? closeAddPanel : () => setHarnessPanel(null)} />
        </Suspense>
      )}
      {showAgentRoster && (
        <Suspense fallback={null}>
          <AgentRoster conversation={current} workspace={projectWorkspaceRoot} agents={members} close={() => setShowAgentRoster(false)} />
        </Suspense>
      )}

      {wallpaperPeek && prefs.bingWallpaper && (
        <aside
          className={`wallpaper-peek ${wallpaperPeek.status}`}
          role="status"
          aria-live="polite"
          onMouseEnter={() => window.clearTimeout(wallpaperPeekTimer.current)}
          onMouseLeave={() => {
            if (wallpaperPeek.status === "loading") return;
            wallpaperPeekTimer.current = window.setTimeout(() => setWallpaperPeek(null), 2500);
          }}
        >
          <button type="button" className="wallpaper-peek-close" aria-label="Close preview" onClick={() => setWallpaperPeek(null)}>
            ×
          </button>
          <div className="wallpaper-peek-frame">
            {wallpaperPeek.status === "ready" && wallpaper ? (
              <img src={wallpaper.data_url} alt={wallpaper.title ?? "Current Bing wallpaper"} />
            ) : (
              <div className="wallpaper-peek-placeholder">
                {wallpaperPeek.status === "failed" ? "Couldn't load this day's wallpaper" : "Loading…"}
              </div>
            )}
          </div>
          <div className="wallpaper-peek-meta">
            <div className="wallpaper-peek-day">
              {wallpaperDayLabel(wallpaperPeek.index)} · {wallpaperPeek.index + 1} of {BING_MAX_INDEX + 1}
            </div>
            {wallpaperPeek.status === "ready" && wallpaper && (
              <>
                <div className="wallpaper-peek-title">{wallpaper.title ?? formatBingDate(wallpaper.date)}</div>
                <div className="wallpaper-peek-sub">
                  {formatBingDate(wallpaper.date)}
                  {wallpaper.copyright ? ` · ${wallpaper.copyright}` : ""}
                </div>
              </>
            )}
          </div>
        </aside>
      )}
      {activeCommandEdit && (
        <CommandEditDialog
          key={`${activeCommandEdit.eventId}#${activeCommandEdit.index}`}
          original={activeCommandEdit.code}
          shell={activeCommandEdit.shell}
          opener={activeCommandEdit.opener}
          busy={busyCommands.has(`${activeCommandEdit.eventId}#${activeCommandEdit.index}`)}
          onClose={() => setCommandEdit((target) => target === activeCommandEdit ? null : target)}
          onRun={async (code) => (await api.runEditedCommand(
            activeCommandEdit.conversation, activeCommandEdit.eventId, activeCommandEdit.index, code,
          )) !== null}
        />
      )}
      {showFeatureRequest && (
        <div className="modal-backdrop feature-request-backdrop" onClick={closeFeatureRequest}>
          <form
            className="modal feature-request-modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="feature-request-title"
            onClick={(event) => event.stopPropagation()}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                closeFeatureRequest();
                return;
              }
              if (event.key !== "Tab") return;
              const focusable = Array.from(event.currentTarget.querySelectorAll<HTMLElement>(
                'input:not(:disabled), textarea:not(:disabled), button:not(:disabled), [tabindex]:not([tabindex="-1"])',
              )).filter((element) => !element.hasAttribute("hidden"));
              const next = wrappedFocusIndex(
                focusable.indexOf(document.activeElement as HTMLElement),
                focusable.length,
                event.shiftKey,
              );
              if (next >= 0) {
                event.preventDefault();
                focusable[next].focus();
              }
            }}
            onSubmit={(event) => {
              event.preventDefault();
              void submitFeatureRequest();
            }}
          >
            <h2 id="feature-request-title">Add Button/Feature</h2>
            <p className="muted small">
              Describe what should appear and how it should behave. Add sends the request to every council member with usage available.
            </p>
            <label className="feature-request-field">
              <span>Name</span>
              <input
                autoFocus
                value={featureName}
                maxLength={FEATURE_NAME_MAX}
                disabled={featureRequestBusy}
                onChange={(event) => setFeatureName(event.target.value)}
                placeholder="Example: Compare Branches"
              />
            </label>
            <label className="feature-request-field">
              <span>Description</span>
              <textarea
                value={featureDescription}
                maxLength={FEATURE_DESCRIPTION_MAX}
                disabled={featureRequestBusy}
                onChange={(event) => setFeatureDescription(event.target.value)}
                placeholder="What it should do, where it belongs, and any interaction or visual details…"
                rows={6}
              />
            </label>
            <div className="feature-request-count muted small">
              {featureDescription.length.toLocaleString()} / {FEATURE_DESCRIPTION_MAX.toLocaleString()}
            </div>
            {featureRequestError && <p className="error small" role="alert">{featureRequestError}</p>}
            <div className="row end">
              <button type="button" className="btn ghost" disabled={featureRequestBusy} onClick={closeFeatureRequest}>Cancel</button>
              <button
                type="submit"
                className="btn primary"
                disabled={featureRequestBusy || !featureName.trim() || !featureDescription.trim()}
              >
                {featureRequestBusy ? "Sending…" : "Add"}
              </button>
            </div>
          </form>
        </div>
      )}
      {storage.dialog}
      {showLocalAiPreferences && (
        <LocalAiPreferences
          agents={orderedLocalAis}
          favorite={localAiFavorite}
          order={localAiOrder}
          customOrder={localAiOrder.length > 0}
          autoBackup={autoLocalBackup}
          minFreeRamMb={localBackupMinFreeRamMb}
          cloudBelowPercent={localBackupCloudBelowPercent}
          onSave={saveLocalAiPreferences}
          onScout={() => api.scoutLocalModels()}
          onMove={storage.move}
          archiveError={storage.error}
          onAdopt={adoptLocalModel}
          onPractice={startPracticeRun}
          onPracticeReport={() => api.practiceReport()}
          onClose={closeLocalAiPreferences}
        />
      )}
      {showRuleBooks && <RuleBooks conversation={current} onClose={() => setShowRuleBooks(false)} />}
      {demoTour && <DemoDirector />}
      {chooseRepository && <UpdateRepository current={repository} close={() => setChooseRepository(false)}
        saved={(repo) => {
          sourceRevision.current++;
          setUpdateRepository(repo);
          setRepository(getUpdateRepository());
          setUpdate(null);
          setStaged(null);
          setInstallerRequest(null);
          setDownloadError("");
          setUpdateNote(repo ? "Update repository verified." : "GitHub update checks disconnected.");
        }} />}
      {showSettings && !showRuleBooks && (
        <div className="modal-backdrop" onClick={() => setShowSettings(false)}>
          <div className="modal settings-modal" role="dialog" aria-modal="true" aria-labelledby="settings-dialog-title" onClick={(e) => e.stopPropagation()}>
            <h2 id="settings-dialog-title">Settings</h2>
            <SettingsNav onClose={() => setShowSettings(false)} />
            <div className="settings-grid">
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-appearance">
                <h3 id="settings-appearance">Appearance</h3>
                <div className="section-label">Theme</div>
            <div className="themes">
              {THEMES.map((t) => (
                <button
                  title={`Use the ${t.name} theme`}
                  key={t.id}
                  className={`theme-card ${prefs.theme === t.id ? "on" : ""}`}
                  data-preview={t.id}
                  onClick={() => setPrefs({ ...prefs, theme: t.id })}
                >
                  <span className="swatch" />
                  <b>{t.name}</b>
                  <small>{t.note}</small>
                </button>
              ))}
            </div>
            <p className="theme-hint">You can create your own theme by asking the AIs.</p>
            <Suspense fallback={null}>
              <BackdropSettings prefs={prefs.backdrop} modes={backdropModes} update={updateBackdrop} />
            </Suspense>
            <label className="toggle">
              <input type="checkbox" checked={prefs.effects} onChange={(e) => setPrefs({ ...prefs, effects: e.target.checked })} />
              Visual effects (scanlines, glow and animation in neon themes)
            </label>
            <label className="toggle">
              <input
                type="checkbox"
                checked={prefs.showComposerTools}
                onChange={(e) => setPrefs({ ...prefs, showComposerTools: e.target.checked })}
              />
              Show persona and advanced chat controls
            </label>
            <LiveRepliesSwitch
              on={council?.live_replies ?? true}
              onSaved={(on) => setCouncil((c) => (c ? { ...c, live_replies: on } : c))}
              onError={setError}
            />
            <label className="toggle">
              <input
                type="checkbox"
                checked={prefs.bingWallpaper}
                onChange={(e) => setPrefs({ ...prefs, bingWallpaper: e.target.checked })}
              />
              Bing daily wallpaper (with dark frosted glass overlay)
            </label>
            {prefs.bingWallpaper && (
              <div className="wallpaper-actions">
                <button
                  type="button"
                  className="btn small-btn"
                  title="Download and apply today's wallpaper from Bing automatically"
                  onClick={() => {
                    setWallpaperPeek(null);
                    setWallpaperIndex(0);
                    setWallpaperRefresh((request) => request + 1);
                  }}
                >
                  🔄 Download & Apply Today's Wallpaper
                </button>
                <div className="wallpaper-nav" role="group" aria-label="Browse Bing wallpapers">
                  <button
                    type="button"
                    className="btn small-btn"
                    disabled={wallpaperIndex >= BING_MAX_INDEX}
                    title="Show the previous day's Bing wallpaper"
                    onClick={() => stepWallpaper("prev")}
                  >
                    ‹ Previous
                  </button>
                  <span className="muted small wallpaper-nav-day">{wallpaperDayLabel(wallpaperIndex)}</span>
                  <button
                    type="button"
                    className="btn small-btn"
                    disabled={wallpaperIndex <= 0}
                    title="Show the next (newer) Bing wallpaper"
                    onClick={() => stepWallpaper("next")}
                  >
                    Next ›
                  </button>
                </div>
                {wallpaper && (
                  <span className="muted small">
                    {wallpaper.title ? `Active: ${wallpaper.title}` : `Active: ${wallpaper.date}`}
                  </span>
                )}
              </div>
            )}
              <FeatureSettings pane="appearance" />
            </section>
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-access">
                <h3 id="settings-access">AI permissions</h3>
                <div className="section-label">AI access</div>
            <p className="muted small">
              Applies in the conversation's project folder or the default folder below. In automatic chat folders,
              access is capped at Edit. Chat-only AIs stay chat-only.
            </p>
            <label className="access-row">
              <span className="agent-name">Every AI</span>
              <select value={council?.default_access ?? "chat"} onChange={(e) => changeDefaultAccess(e.target.value as Access)}>
                {ACCESS_LEVELS.map((l) => (
                  <option key={l.id} value={l.id}>
                    {l.name}
                  </option>
                ))}
              </select>
              <small className="muted">The standard for all AIs, including ones added later. Below, set one AI differently.</small>
            </label>
            <div className="row">
              <span className="muted small">Default project folder:</span>
              <b className="small">{council?.default_workspace ?? "none"}</b>
              <button title="Choose the folder new conversations start in" className="link" onClick={() => chooseDefaultFolder()}>
                choose
              </button>
              {council?.default_workspace && (
                <button title="New conversations start without a project folder" className="link" onClick={() => chooseDefaultFolder(true)}>
                  clear
                </button>
              )}
            </div>
            <div className="access-list">
              {members.map((a) => (
                <label key={a.id} className={`access-row agent-${a.id}`}>
                  <span className="agent-name">{a.name}</span>
                  <select value={a.access} onChange={(e) => changeAccess(a, e.target.value as Access)}>
                    {ACCESS_LEVELS.map((l) => (
                      <option key={l.id} value={l.id}>
                        {l.name}
                      </option>
                    ))}
                  </select>
                  <small className="muted">{ACCESS_LEVELS.find((l) => l.id === a.access)?.note}</small>
                </label>
              ))}
            </div>
            <div className="row">
              <button title="Give the AIs full access to the project folder: they can edit files and run commands without asking" className="btn ghost" onClick={fullCapacity}>
                Full capacity
              </button>
              <span className="muted small">Every AI becomes Unrestricted in the project folder, everyone is asked, and Discuss is on.</span>
            </div>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.isolate_agents ?? false}
                onChange={(e) => {
                  const on = e.target.checked;
                  api.setIsolateAgents(on).then(() => setCouncil((c) => (c ? { ...c, isolate_agents: on } : c))).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Isolated copies in Full capacity (separate git worktree on branch <code>consilium/&lt;id&gt;</code> for each AI)
            </label>
            <p className="muted small">
              When on, Full-capacity AIs make changes in their own branch. Their edits don't touch your checkout until you review and merge them in the Branches panel.
            </p>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.auto_run_commands ?? false}
                onChange={(e) => {
                  const on = e.target.checked;
                  api.setAutoRunCommands(on).then(() => savedAutomation("auto_run_commands", on)).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Always run command boxes from Full-capacity AIs on this computer
            </label>
            <p className="muted small">
              Eligible {terminalName} commands run automatically in chats owned by this computer.
              For a chat owned by a linked computer, use that chat’s Auto-run and Full capacity settings here.
              Risky, administrator and install commands still wait for review. Local AI Git pushes wait too.
            </p>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.super_harness ?? true}
                onChange={(e) => {
                  const on = e.target.checked;
                  api.setSuperHarness(on).then(() => setCouncil((c) => (c ? { ...c, super_harness: on } : c))).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Use SwitchBlade{switchBladeMark} automatically with local AIs
            </label>
            <p className="muted small">
              Solve supported calculations locally and add short guidance for coding, reasoning and writing.
              You can still run SwitchBlade from Harnesses when this is off. See the Local AI work log for diagnostics when logging is on.
            </p>
            {switchBladeUpdates}
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.local_focus ?? true}
                onChange={(e) => {
                  const on = e.target.checked;
                  api.setLocalFocus(on).then(() => setCouncil((c) => (c ? { ...c, local_focus: on } : c))).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Keep local AIs on the request
            </label>
            <p className="muted small">
              With project read access, Consilium can include short excerpts from files named in your request.
              Proposed edits follow the usual command approval rules.
            </p>
            <p className="muted small">
              A local model gets short instructions built around your latest request. A reply that only looks around the project,
              repeats a command or hands the work back as questions is sent back to it once; a command that still only looks around is shown but not run.
            </p>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.local_checks ?? true}
                onChange={(e) => {
                  const on = e.target.checked;
                  api.setLocalChecks(on).then(() => setCouncil((c) => (c ? { ...c, local_checks: on } : c))).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Check a local AI's work before it counts as done
            </label>
            <p className="muted small">
              In a chat with Auto-run on, when a local model says its work is finished Consilium runs the project's own checks
              (types, lint, tests, and a scan for silenced checks). A failure goes back to the model with the failing lines, and
              the task stays open until the checks pass. A project can list its own checks in <code>.consilium/checks.txt</code>.
            </p>
            <label className="field">
              Local AIs work in{" "}
              <select
                value={council?.local_mode ?? "code"}
                onChange={(e) => {
                  const mode = e.target.value as "code" | "plan" | "debug";
                  api.setLocalMode(mode).then(() => setCouncil((c) => (c ? { ...c, local_mode: mode } : c))).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              >
                <option value="code">Code mode: read, change, build and test</option>
                <option value="plan">Plan mode: read only, answer with a plan</option>
                <option value="debug">Debug mode: reproduce the failure before changing a file</option>
              </select>
            </label>
            <p className="muted small">
              A command the mode does not allow is shown as text and not run. Start a message with <code>/plan</code>,{" "}
              <code>/debug</code> or <code>/code</code> to use a mode for that request only.
            </p>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.project_memory ?? true}
                onChange={(e) => {
                  const on = e.target.checked;
                  api.setProjectMemory(on).then(() => setCouncil((c) => (c ? { ...c, project_memory: on } : c))).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Keep a project memory
            </label>
            <p className="muted small">
              AIs working in a project folder get a short extract of its <code>memory/</code> files (the brief, the technical notes,
              what is current, and past decisions), and can add what they finished or decided. The files stay in the project, where
              you can read, edit or delete them.
            </p>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.handover_log ?? false}
                onChange={(e) => {
                  const on = e.target.checked;
                  api.setHandoverLog(on).then(() => setCouncil((c) => (c ? { ...c, handover_log: on } : c))).catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Keep a log of hand-overs for fine-tuning
            </label>
            <p className="muted small">
              Off unless you turn it on. When a local AI hands a request to a cloud AI, the request, the local attempt and the cloud
              AI's next reply are saved to <code>logs/handovers.jsonl</code> in Consilium's data folder, with keys and tokens masked.
              Nothing is uploaded. <code>scripts/curate-handovers.mjs</code> turns the log into training pairs for you to review.
            </p>
            <LocalWorkLogSwitch
              on={council?.local_work_log ?? true}
              onSaved={(on) => setCouncil((c) => (c ? { ...c, local_work_log: on } : c))}
              onError={setError}
            />
            <LocalThinkingSwitch
              on={council?.local_thinking ?? true}
              onSaved={(on) => setCouncil((c) => (c ? { ...c, local_thinking: on } : c))}
              onError={setError}
            />
            <LocalShapedRepliesSwitch
              on={council?.local_shaped_replies ?? false}
              onSaved={(on) => setCouncil((c) => (c ? { ...c, local_shaped_replies: on } : c))}
              onError={setError}
            />
            <MeaningSearchSettings
              on={council?.meaning_search ?? false}
              onSaved={(on) => setCouncil((c) => (c ? { ...c, meaning_search: on } : c))}
              onError={setError}
            />
            <div className="section-label">Rule books</div>
            <p className="muted small">
              The standards your AIs work to: coding, Git and CI, security, UI, verification and more. Local AIs get the core rules with
              every request; read, change, add or switch off any rule book.
            </p>
            <div className="row">
              <button type="button" className="btn" aria-haspopup="dialog" onClick={() => setShowRuleBooks(true)}>Rule books…</button>
            </div>
              <FeatureSettings pane="access" />
            </section>
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-council">
                <h3 id="settings-council">Council and automation</h3>
            <GuidesSwitch
              on={council?.guides_on_demand ?? true}
              onSaved={(on) => setCouncil((c) => (c ? { ...c, guides_on_demand: on } : c))}
              onError={setError}
            />
            <ShortHistorySwitch
              on={council?.short_history ?? true}
              onSaved={(on) => setCouncil((c) => (c ? { ...c, short_history: on } : c))}
              onError={setError}
            />
                <div className="section-label">Council memory</div>
            <p className="muted small">
              Notes every AI receives in every conversation. They add to it with a REMEMBER: line; you can edit or clear it
              here. A project's own shared notes go in a CONSILIUM.md file in its folder.
            </p>
            <textarea
              className="memory-editor"
              value={memoryText}
              onChange={(e) => {
                setMemoryText(e.target.value);
                setMemoryDirty(true);
              }}
              rows={6}
              placeholder="- The human prefers short answers&#10;- Builds use npm run app:build"
            />
            <div className="row">
              <button title="Save your edits to the shared memory every AI reads" className="btn ghost" onClick={saveMemory} disabled={!memoryDirty}>
                Save memory
              </button>
            </div>
            {/* This panel asks the app directly, so it is left out while the demo plays in the app. */}
            {!(IN_SHELL && demoTour) && <MemoryInspector conversation={current} agents={members.length ? members : agents} />}
            <div className="section-label">Auto-continue</div>
            <label className="toggle">
              <input type="checkbox" checked={council?.auto_continue ?? true} onChange={(e) => toggleAutoContinue(e.target.checked)} />
              Keep working through the task board without being told to continue
            </label>
            <p className="muted small">
              When a turn ends with tasks still open, the AIs start another round 20 seconds later. It pauses after 8 rounds
              on its own, after 2 rounds that change nothing on the board, while a request waits for your answer, and when
              you press Stop. Any message from you starts it again.
            </p>
            <div className="section-label">Usage</div>
            <p className="muted small">
              Each AI's card shows its current model's allowance left, with its whole plan underneath, and when they reset.
              Every AI is told where everyone stands, so they know when the others will be back.
            </p>
            <label className="toggle">
              <input type="checkbox" checked={council?.reset_forecast ?? false} onChange={(e) => toggleForecast(e.target.checked)} />
              Forecast the next global Codex reset (unofficial, from{" "}
              <button title="Open codex-reset.com, the unofficial source of the reset forecast" className="link" onClick={() => openUrl(FORECAST_SITE)}>
                codex-reset.com
              </button>
              ; asks that site every 15 minutes at most)
            </label>
            <div className="section-label">Saved approvals</div>
            <p className="muted small">
              Admin and install commands you chose to <b>Always allow</b>. Any AI may run these exact commands on this
              computer without asking again; anything else still asks. Your computer still shows its own password prompt.
            </p>
            {(council?.saved_grants ?? []).length === 0 ? (
              <p className="muted small">None yet.</p>
            ) : (
              <ul className="saved-grants">
                {(council?.saved_grants ?? []).map((grant) => {
                  const install = grant.startsWith("install\u0000");
                  return (
                    <li key={grant}>
                      <span className="saved-grant-kind">{install ? "Install" : "Admin"}</span>
                      <code>{install ? grant.slice("install\u0000".length) : grant}</code>
                      <button
                        title="Stop always allowing this command; the AIs will ask again"
                        className="btn ghost small-btn"
                        onClick={() => api.forgetApproval(grant).then(setCouncil).catch((e) => setError(`Couldn't remove it: ${e}`))}
                      >
                        Remove
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
              <FeatureSettings pane="council" />
            </section>
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-tools">
                <h3 id="settings-tools">Tools and terminal</h3>
                <div className="section-label">Tools</div>
            <Suspense fallback={null}>
              <OfflineSkills copyText={copyText} />
              <EnvironmentAudit key={current ?? ""} conversation={current ?? undefined} />
              <McpServers />
              <NetworkDisplays />
              <AppHarness pilots={pilots} />
            </Suspense>
            <ToolsSettings
              ais={members.map((a) => ({ id: a.id, name: a.name }))}
              onSend={async (text, to) => {
                if (!current) throw new Error("open a conversation first");
                await api.send(current, text, [to], 1);
              }}
            />
            <div className="section-label">Terminal</div>
            <p className="muted small">
              Talk to the council from a terminal too, in the same conversations: <code>consilium chat</code>, or{" "}
              <code>consilium ask "…"</code> for one question. The app and the terminal can be open at the same time;
              a message sent in one joins the AIs' turn in the other.
            </p>
            <div className="row">
              <button title="Install the consilium command so you can talk to the council from a terminal" className="btn ghost" onClick={installCli}>
                {cli?.installed ? "Reinstall terminal command" : "Install terminal command"}
              </button>
              <span className="muted small">{cli ? (cli.installed ? `Installed: ${cli.path}` : "Not installed yet") : ""}</span>
            </div>
            {cli?.note && <pre className="cli-note small">{cli.note}</pre>}
              <FeatureSettings pane="tools" />
            </section>
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-voice-packs">
                <h3 id="settings-voice-packs">Voice &amp; audio packs</h3>
                <VoicePacksSettings agents={members.length ? members : agents} preview={(agent, name) => speakerRef.current?.preview(agent, name)} />
              <FeatureSettings pane="voice-packs" />
              </section>
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-model-packs">
                <h3 id="settings-model-packs">Model packs &amp; offline training</h3>
                <TrainingPacks events={events} conversation={current} onModelChanged={refreshAgents} />
              <FeatureSettings pane="model-packs" />
              </section>
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-connections">
                <h3 id="settings-connections">Connections</h3>
                <div className="section-label">Messaging</div>
            <MessagingSettings />
            <div className="section-label">System and Azure voice fallback</div>
            <VoiceSettings agents={members.length ? members : agents} preview={(agent, name) => speakerRef.current?.preview(agent, name)} />
            <div className="section-label">Multi-Computer Sync (Mac &amp; Windows)</div>
            <LinkSettings />
              <FeatureSettings pane="connections" />
            </section>
              <section className="settings-pane" tabIndex={0} aria-labelledby="settings-application">
                <h3 id="settings-application">App and updates</h3>
                <div className="section-label">Keyboard shortcut</div>
            <p className="muted small">
              {quickSummonAvailable
                ? `Press ${OS === "mac" ? "Command+Option+Shift" : "Ctrl+Alt"}+Space to ${prefs.floatingPrompt ? "open a floating prompt. Enter adds text to the current draft for review without sending." : "bring Consilium forward and focus the current draft."}`
                : "The global quick-summon shortcut is unavailable on this computer."}
            </p>
            {quickSummonAvailable && (
              <label className="toggle">
                <input type="checkbox" checked={prefs.floatingPrompt === true}
                  onChange={(event) => {
                    const floatingPrompt = event.target.checked;
                    setPrefs((p) => ({ ...p, floatingPrompt }));
                  }} />
                Use a floating prompt for quick summon
              </label>
            )}
            <div className="section-label">Demo</div>
            <p className="muted small">
              Watch Consilium build a 3D T. rex for a video game, or make a short anime film, start to finish. The conversation is scripted; every card, button and file in it is the app itself. Nothing you have here is touched, and the AIs' own work carries on.
            </p>
            <button type="button" className="btn" onClick={() => playDemo(currentRef.current, draftBox.current?.get() ?? "")}>
              ▶ Play the demo
            </button>{" "}
            <button type="button" className="btn" onClick={() => playDemo(currentRef.current, draftBox.current?.get() ?? "", "anime")}>
              ▶ Play the anime demo
            </button>
            <div className="section-label">Updates</div>
            <div className="row wrap">
              <span className="muted small">{repository ?? "No update repository connected"}</span>
              <button className="btn ghost" disabled={updating || downloadingUpdate || requestingInstallers}
                onClick={() => setChooseRepository(true)}>{repository ? "Change repository" : "Connect my repository"}</button>
            </div>
            <label className="toggle">
              <input
                type="checkbox"
                checked={prefs.autoUpdate}
                onChange={(e) => setPrefs({ ...prefs, autoUpdate: e.target.checked })}
              />
              Check GitHub for a new version every 30 minutes
            </label>
            <label className="toggle">
              <input
                type="checkbox"
                checked={prefs.autoApplyUi}
                onChange={(e) => setPrefs({ ...prefs, autoApplyUi: e.target.checked })}
              />
              Apply screen-only updates by themselves, with no restart (waits until you pause; your chat and draft stay)
            </label>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.auto_install_updates ?? true}
                onChange={(e) => {
                  const on = e.target.checked;
                  api
                    .setAutoInstallUpdates(on)
                    .then(() => setCouncil((c) => (c ? { ...c, auto_install_updates: on } : c)))
                    .catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Install Consilium updates and restart automatically (the AIs' work resumes after; waits for running commands)
            </label>
            <label className="toggle">
              <input
                type="checkbox"
                checked={council?.auto_update_agent_clis ?? true}
                onChange={(e) => {
                  const on = e.target.checked;
                  api
                    .setAutoUpdateAgentClis(on)
                    .then(() => setCouncil((c) => (c ? { ...c, auto_update_agent_clis: on } : c)))
                    .catch((err) => setError(`Couldn't update setting: ${err}`));
                }}
              />
              Automatically update supported AI command-line tools and restart Consilium when idle
            </label>
            <p className="muted small">
              Checks publisher releases for recognized standalone and npm CLI installations. Desktop-bundled and other managed tools keep their owner's updates.
            </p>
            <div className="row">
              <button title="Check GitHub for a newer Consilium release now" className="btn ghost" onClick={checkNow}>
                Check GitHub now
              </button>
              <button
                className="btn primary"
                disabled={!staged || updating}
                onClick={updateNow}
                title={
                  staged
                    ? `Pause the AIs, install ${staged.version} (now ${staged.current}) and restart. Their work resumes after the restart.`
                    : update
                      ? `${update.latest} is on GitHub but hasn't finished downloading yet. This button lights up when it's ready to install.`
                      : "You're on the newest version. This button lights up when a new one is ready to install."
                }
              >
                {updating ? "Updating…" : staged ? `Update Now · ${staged.version}` : "Update Now"}
              </button>
              <button title="Open the releases in your GitHub repository" className="link" disabled={!repository} onClick={() => void openUpdateLink(RELEASES_URL)}>
                All releases
              </button>
              <span className="muted update-status">
                {updatePhase && <UpdateEmblem phase={updatePhase} version={downloadingVersion} />}
                {downloadingUpdate ? `${updateEmblemLabel("downloading", downloadingVersion)}…` : updateNote}
              </span>
            </div>
            {downloadError && <p className="error small" role="status">{downloadError}</p>}
            <div className="row wrap">
              <button className="btn ghost" disabled={requestingInstallers || !repository} onClick={() => void buildInstallers()}>
                {requestingInstallers ? "Requesting installer builds…" : "Build draft installers"}
              </button>
              <button className="link" disabled={!repository} onClick={() => void openUpdateLink(`https://github.com/${repository}/actions/workflows/release.yml`)}>
                Installer builds
              </button>
            </div>
            {installerRequest && (
              <p className="muted small" role="status">
                {installerRequest.message}{" "}
                {installerRequest.url && (
                  <button className="link" onClick={() => openUrl(installerRequest.url!)}>Open this build</button>
                )}
              </p>
            )}
            <p className="muted small">
              Consilium checks the downloaded installer against GitHub's fingerprint.
              {" "}{council?.auto_install_updates ?? true
                ? "The app installs the update and restarts automatically after running commands finish."
                : "Click Update Now when the installer is ready."}
            </p>
            {offlineUpdates && (offlineUpdates.items.length > 0 || offlineUpdates.error) && (
              <div className="settings-note" role="status">
                <strong>Offline local-AI updates</strong>
                {offlineUpdates.error ? (
                  <p className="error small">{offlineUpdates.error}</p>
                ) : (
                  <>
                    <p className="muted small">
                      {offlineUpdates.pending + offlineUpdates.publishing + offlineUpdates.failed} waiting or retrying;{" "}
                      {offlineUpdates.published} pushed as {offlineUpdates.published === 1 ? "a PR" : "PRs"}. Exact commits stay queued across restarts and reconnects.
                    </p>
                    {offlineUpdates.items.slice(-3).map((item) => (
                      <p className="muted small" key={`${item.commit}-${item.branch}`}>
                        <code>{item.commit}</code> · {item.state} · {item.detail}{" "}
                        {item.pr_url && <button className="link" onClick={() => openUrl(item.pr_url!)}>Open PR</button>}
                      </p>
                    ))}
                  </>
                )}
              </div>
            )}
            <p className="muted small">
              Conversations stay on this computer. CLI agents use their provider's existing sign-in.
              Optional API-agent keys are stored locally.
            </p>
              <FeatureSettings pane="application" />
            <Suspense fallback={null}>
              <UpgradeProgress key={current} conversation={ownsChat && meta?.id === current ? current : null} />
            </Suspense>
            </section>
              <FeatureSettingsPanes />
            </div>
            <div className="row end settings-footer">
              <button title="Close Settings" className="btn primary" onClick={() => setShowSettings(false)}>
                Done
              </button>
            </div>
          </div>
        </div>
      )}
      {addPanel === "choose" && (
        <div className="modal-backdrop" onClick={closeAddPanel}>
          <div className="modal confirm-modal" role="dialog" aria-modal="true" aria-labelledby="add-title"
            onClick={(e) => e.stopPropagation()} onKeyDown={(e) => { if (e.key === "Escape") closeAddPanel(); }}>
            <h2 id="add-title">Add to Consilium</h2>
            <button autoFocus className="btn ghost add-choice" onClick={() => setAddPanel("ai")}>
              <span aria-hidden="true">🤖</span> Add an AI
              <small>Set up a provider or a local model, check it, and add it to the council.</small>
            </button>
            <button className="btn ghost add-choice" onClick={() => setAddPanel("device")}>
              <span aria-hidden="true">💻</span> Connect a device
              <small>Pair a Windows or Mac computer and test the connection.</small>
            </button>
            <button className="btn ghost add-choice" onClick={() => setAddPanel("harness")}>
              <span aria-hidden="true">🧰</span> Add New Harnesses
              <small>Add a workflow or app to the Council and choose a cloud or local AI to run it.</small>
            </button>
            <div className="row end"><button className="btn ghost" onClick={closeAddPanel}>Cancel</button></div>
          </div>
        </div>
      )}
      {addPanel === "device" && (
        <div className="modal-backdrop" onClick={closeAddPanel}>
          <div className="modal" role="dialog" aria-modal="true" aria-labelledby="add-device-title"
            onClick={(e) => e.stopPropagation()} onKeyDown={(e) => { if (e.key === "Escape") closeAddPanel(); }}>
            <h2 id="add-device-title" tabIndex={-1} ref={focusAddHeading}>Connect a device</h2>
            <ol className="addai-steps">
              <li>Open Consilium on both computers, connect them to the same network, and enable sync below.</li>
              <li>Generate a pairing code on one computer. Enter its address and code on the other.</li>
              <li>Under Paired Computers, select Test Connection to verify the handshake and routes.</li>
            </ol>
            <LinkSettings />
            <div className="row end">
              <button className="btn ghost" onClick={() => setAddPanel("choose")}>Back</button>
              <button className="btn primary" onClick={closeAddPanel}>Done</button>
            </div>
          </div>
        </div>
      )}
      {addPanel === "ai" && (
        <div className="modal-backdrop" onClick={closeAddPanel}>
          <div className="modal" role="dialog" aria-modal="true" aria-labelledby="add-ai-title"
            onClick={(e) => e.stopPropagation()} onKeyDown={(e) => { if (e.key === "Escape") closeAddPanel(); }}>
            <h2 id="add-ai-title" tabIndex={-1} ref={focusAddHeading}>Add an AI</h2>
            <ol className="addai-steps">
              <li>Choose a provider below, or add a custom endpoint for a local or hosted model.</li>
              <li>Complete the steps on its card, then use Check setup to refresh its status.</li>
              <li>Add the model to the council. Test council replies sends one short prompt to each active member and may use provider allowance.</li>
            </ol>
            <p className="muted small">
              Most AIs join through their company's official command-line tool and your own account. Grok and DeepSeek
              have no such tool, so they use an API key you paste here. You can also add any other AI below: a
              service that takes your own key, or a model running on your computer: it is saved only on this computer, never in the chat.
              You decide who joins; an AI in the conversation can suggest one, but only you can add it.
            </p>
            <p className="setup-boundary">
              Consilium can open the official installer, sign-in, account, key, and plan pages. Provider pages open in a
              separate browser window; you enter any identity or payment details and confirm any purchase yourself.
            </p>
            {others.length === 0 && <p className="muted">Every available AI is already in the council.</p>}
            {others.map((a) => {
              const st = agentState(a);
              const portal = PROVIDER_PORTALS[a.id];
              return (
                <div key={a.id} className={`addai-card agent-${a.id}`}>
                  <div className="addai-head">
                    <span className={`dot dot-${st}`} />
                    <span className="agent-name">{a.name}</span>
                    <span className="muted small">
                      {a.company} · {a.tool}
                      {a.version ? ` · ${a.version}` : ""}
                    </span>
                    {a.local_power && (
                      <LocalPowerButton agent={a} compact conversation={current} onChanged={refreshAgentsAfterPower} onError={(e) => setError(e)} />
                    )}
                    {a.custom && (
                      <button
                        title="Delete this AI you added, and its saved key"
                        className="link danger-link"
                        onClick={() => api.removeCustomAi(a.id).then(refreshAgents).catch((e) => setError(String(e)))}
                      >
                        delete
                      </button>
                    )}
                  </div>
                  {a.transport === "api" ? (
                  <ol className="addai-steps">
                    <li>
                      Create or open your {a.company} account
                      {portal && (
                        <button title="Open this AI's account page in your browser" className="btn ghost small-btn" onClick={() => openUrl(portal.account).catch((e) => setError(String(e)))}>
                          {portal.accountLabel}
                        </button>
                      )}
                      {portal?.plan && portal.plan !== portal.account && (
                        <button title="Open this AI's plans and billing page in your browser; you enter any payment details yourself" className="link" onClick={() => openUrl(portal.plan!).catch((e) => setError(String(e)))}>
                          billing / plans
                        </button>
                      )}
                    </li>
                    <li className={st === "ready" ? "done" : ""}>
                      {st === "ready" ? `API key saved (model ${a.version ?? "?"})` : `Paste your ${a.company} API key`}
                      <ApiKeyField agent={a} onSaved={refreshAgents} onError={(e) => setError(e)} />
                    </li>
                    <li>
                      Add to the council
                      <button title="Add this AI to the council for this conversation" className="btn primary small-btn" disabled={st !== "ready"} onClick={() => addMember(a)}>
                        Add {a.name}
                      </button>
                    </li>
                  </ol>
                  ) : (
                  <ol className="addai-steps">
                    <li className={st !== "missing" ? "done" : ""}>
                      Install the {a.tool}
                      {st === "missing" && (
                        <button title="Install this AI's command-line tool in a terminal window" className="btn ghost small-btn" onClick={() => setupAgent(a)}>
                          Install
                        </button>
                      )}
                    </li>
                    <li className={st === "ready" ? "done" : ""}>
                      Sign in with your {a.company} account
                      {st === "signin" && (
                        <button title="Open this AI's sign-in in a terminal window" className="btn ghost small-btn" onClick={() => setupAgent(a)}>
                          Sign in
                        </button>
                      )}
                    </li>
                    <li>
                      Add to the council
                      <button title="Add this AI to the council for this conversation" className="btn primary small-btn" disabled={st !== "ready"} onClick={() => addMember(a)}>
                        Add {a.name}
                      </button>
                    </li>
                    {a.update_available && (
                      <li className="optional-step">
                        {a.tool} {a.version ?? ""} · {a.latest_version} available
                        <button
                          title={`Open ${a.name}'s matching publisher updater; the terminal waits for your approval`}
                          className="link"
                          onClick={() => setupAgent(a, "update")}
                        >
                          Update
                        </button>
                      </li>
                    )}
                    {portal?.plan && (
                      <li className="optional-step">
                        Optional: review higher provider limits
                        <button title="Open this AI's plans page in your browser; you enter any payment details yourself" className="link" onClick={() => openUrl(portal.plan!).catch((e) => setError(String(e)))}>
                          open plans
                        </button>
                      </li>
                    )}
                  </ol>
                  )}
                  {st !== "ready" && <p className="muted small">{a.hint}{a.transport === "api" ? "" : " When you're done, come back here; it checks again automatically."}</p>}
                </div>
              );
            })}
            <CustomAiForm
              availableGiB={pressure ? (pressure.available_memory_mb ?? pressure.total_memory_mb * (1 - pressure.memory_percent / 100)) / 1024 : undefined}
              onAdded={(id) => {
                refreshAgents();
                setToast(`Added @${id}. Press "Add" on its card to bring it into the council.`);
                setTimeout(() => setToast(null), 7000);
              }}
              onError={(e) => setError(e)}
            />
            <div className="section-label">In the council</div>
            {members.map((a) => {
              const check = checks[a.id];
              return (
                <div key={a.id} className="member-row">
                  <span className={`agent-name agent-${a.id}`}>{a.name}</span>
                  <span className="muted small">{a.company}</span>
                  {check && (
                    <small className="muted" role="status" title={check === "running" ? undefined : check.detail}>
                      {check === "running" ? "Testing…" : check.ok ? "Replied" : "Couldn't reply"}
                    </small>
                  )}
                  <span className="spacer" />
                  <button title="Take this AI out of the council (at least one must stay)" className="link danger-link" disabled={members.length < 2} onClick={() => removeMember(a)}>
                    remove
                  </button>
                </div>
              );
            })}
            <div className="row end">
              <button className="btn ghost" onClick={() => setAddPanel("choose")}>Back</button>
              <button title="Check install and sign-in status" className="btn ghost" onClick={refreshAgents} disabled={agentsRefreshing}>
                {agentsRefreshing ? "Checking…" : "Check setup"}
              </button>
              <button title="Send one short test prompt to each active council member" className="btn ghost"
                onClick={runSelfCheck} disabled={!members.length || Object.values(checks).includes("running")}>
                Test council replies
              </button>
              <button title="Close Add AI" className="btn primary" onClick={closeAddPanel}>
                Done
              </button>
            </div>
          </div>
        </div>
      )}
      {openAppAsk && (
        <div className="modal-backdrop" onClick={() => setOpenAppAsk(null)}>
          <div
            className="modal confirm-modal"
            role="alertdialog"
            aria-labelledby="confirm-open-app-title"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Escape") setOpenAppAsk(null);
            }}
          >
            <h2 id="confirm-open-app-title">Open {openAppAsk}?</h2>
            <p>You asked by voice to open <strong>{openAppAsk}</strong>. Voice alone can't open programs, so please confirm.</p>
            <div className="confirm-actions">
              <button className="btn" autoFocus onClick={() => setOpenAppAsk(null)} title="Don't open it">
                Cancel
              </button>
              <button className="btn primary" onClick={confirmOpenApp} title={`Open ${openAppAsk}`}>
                Open {openAppAsk}
              </button>
            </div>
          </div>
        </div>
      )}
      {confirmDelete && (
        <div className="modal-backdrop" onClick={() => setConfirmDelete(null)}>
          <div
            className="modal confirm-modal"
            role="alertdialog"
            aria-labelledby="confirm-delete-title"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Escape") setConfirmDelete(null);
            }}
          >
            <h2 id="confirm-delete-title">Delete this conversation?</h2>
            <p>
              <strong>{confirmDelete.title}</strong> and all of its messages will be deleted permanently. This can't be undone.
            </p>
            <div className="confirm-actions">
              <button className="btn" autoFocus onClick={() => setConfirmDelete(null)} title="Keep the conversation">
                Cancel
              </button>
              <button className="btn danger" onClick={deleteConfirmed} title="Delete the conversation permanently">
                Delete permanently
              </button>
            </div>
          </div>
        </div>
      )}

      {deleteAllStep === 1 && (
        <div className="modal-backdrop" onClick={closeDeleteAll}>
          <div
            className="modal confirm-modal"
            role="alertdialog"
            aria-labelledby="confirm-delete-all-title"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Escape") closeDeleteAll();
            }}
          >
            <h2 id="confirm-delete-all-title">{deleteAllPlan ? "Delete all conversations?" : "Prepare to delete all conversations"}</h2>
            {deleteAllPlan ? (
              <>
                <p>
                  All conversation history, including messages, attachments and handoff notes, will be deleted from these computers.
                </p>
                {deleteAllComputers}
                <p className="muted small">A second confirmation is required before anything is deleted.</p>
              </>
            ) : deleteAllError ? (
              <p className="error small" role="alert">{deleteAllError}</p>
            ) : (
              <p role="status">Loading the list of computers…</p>
            )}
            <div className="confirm-actions">
              <button className="btn" autoFocus onClick={closeDeleteAll} title="Keep every conversation">
                Cancel
              </button>
              {deleteAllPlan && (
                <button className="btn danger" onClick={() => setDeleteAllStep(2)} title="Continue to the final confirmation">
                  Continue
                </button>
              )}
              {!deleteAllPlan && deleteAllError && <button className="btn" onClick={prepareDeleteAll}>Retry</button>}
            </div>
          </div>
        </div>
      )}

      {deleteAllStep === 2 && (
        <div className="modal-backdrop" onClick={closeDeleteAll}>
          <div
            className="modal confirm-modal"
            role="alertdialog"
            aria-labelledby="final-delete-all-title"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Escape") closeDeleteAll();
            }}
          >
            <h2 id="final-delete-all-title">Permanently delete every conversation?</h2>
            <p>
              Type <strong>DELETE</strong> to permanently delete all conversations from these computers. This can't be undone.
            </p>
            {deleteAllComputers}
            <p className="muted small">A new empty conversation will open on this computer afterwards.</p>
            <input
              className="delete-all-input"
              autoFocus
              value={deleteAllText}
              disabled={deletingAll}
              placeholder="DELETE"
              aria-label="Type DELETE to confirm"
              onChange={(e) => setDeleteAllText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") deleteAllConfirmed();
              }}
            />
            {deleteAllError && <p className="error small" role="alert">{deleteAllError}</p>}
            <div className="confirm-actions">
              <button className="btn" disabled={deletingAll} onClick={closeDeleteAll}>
                {deleteAllError ? "Close" : "Cancel"}
              </button>
              <button
                className="btn danger"
                disabled={deletingAll || deleteAllText.trim().toUpperCase() !== "DELETE"}
                onClick={deleteAllConfirmed}
                title="Delete every conversation permanently"
              >
                {deletingAll ? "Deleting…" : "Delete all permanently"}
              </button>
            </div>
          </div>
        </div>
      )}

      {showRestartModal && (
        <div className="modal-backdrop" onClick={() => !restarting && setShowRestartModal(false)}>
          <div
            className="modal confirm-modal"
            role="alertdialog"
            aria-labelledby="confirm-restart-title"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Escape" && !restarting) setShowRestartModal(false);
            }}
          >
            <h2 id="confirm-restart-title">Restart Consilium</h2>
            <p className="restart-prompt-question"><strong>Are you sure?</strong></p>
            <p className="muted small">
              Work in progress will pause and resume automatically after restart.
            </p>

            <div className="restart-computer-selection">
              <div className="section-label">Choose which Computers to restart:</div>
              <div className="restart-computer-list">
                {restartComputers.map((c) => (
                  <label key={c.id} className="restart-computer-item">
                    <input
                      type="checkbox"
                      checked={selectedRestartComputers.includes(c.id)}
                      disabled={restarting || (!c.isSelf && !c.connected)}
                      onChange={(e) => {
                        if (e.target.checked) {
                          setSelectedRestartComputers((prev) => [...prev, c.id]);
                        } else {
                          setSelectedRestartComputers((prev) => prev.filter((id) => id !== c.id));
                        }
                      }}
                    />
                    <span className="restart-computer-name">
                      <strong>{c.name}</strong>
                      {!c.isSelf && (
                        <span className={`peer-badge ${c.connected ? "connected" : "offline"}`}>
                          {c.connected ? "connected" : "offline"}
                        </span>
                      )}
                    </span>
                  </label>
                ))}
              </div>
            </div>

            <div className="confirm-actions">
              <button
                className="btn"
                autoFocus
                onClick={() => setShowRestartModal(false)}
                disabled={restarting}
                title="Cancel restart"
              >
                Cancel
              </button>
              <button
                className="btn ghost"
                onClick={() => handleRestart(selectedRestartComputers)}
                disabled={restarting || selectedRestartComputers.length === 0}
                title="Restart only the selected computers"
              >
                {restarting ? "Restarting…" : "Restart selected"}
              </button>
              <button
                className="btn danger"
                onClick={() => handleRestart(["all"])}
                disabled={restarting}
                title="Restart this computer and all linked computers"
              >
                {restarting ? "Restarting…" : "Restart all"}
              </button>
            </div>
          </div>
        </div>
      )}

      {budgetWarning && (
        <div className="modal-backdrop" onClick={() => setBudgetWarning(null)}>
          <div
            className="modal"
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="token-warning-title"
            aria-describedby="token-warning-detail"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => { if (e.key === "Escape") setBudgetWarning(null); }}
          >
            <h2 id="token-warning-title" className="error">REQUEST — Daily token warning</h2>
            <p id="token-warning-detail">{budgetWarning.message}</p>
            <div className="row end">
              <button className="btn" autoFocus onClick={() => setBudgetWarning(null)}>Keep draft</button>
              <button
                className="btn primary"
                disabled={budgetWarning.id !== current || budgetWarning.text !== (draftBox.current?.get() ?? "")}
                onClick={() => {
                  setBudgetWarning(null);
                  void send(true);
                }}
              >
                Send anyway
              </button>
            </div>
          </div>
        </div>
      )}

      {showUsage && (
        <div className="modal-backdrop" onClick={() => setShowUsage(false)}>
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            <h2>Token Usage</h2>
            <p className="muted small">
              Provider-reported token counts recorded from CLI outputs (Codex, Claude Code, Antigravity) for each turn.
            </p>
            <label className="row">
              Daily Discuss warning
              <input
                type="number"
                min={0}
                max={Number.MAX_SAFE_INTEGER}
                step={1}
                value={prefs.dailyTokenWarning || ""}
                placeholder="Off"
                onChange={(e) => {
                  const value = e.currentTarget.valueAsNumber;
                  if (e.currentTarget.value === "" || (Number.isSafeInteger(value) && value >= 0)) {
                    setPrefs((previous) => ({ ...previous, dailyTokenWarning: value || 0 }));
                  }
                }}
              />
            </label>
            <p className="muted small">Enter a token count to warn before starting Discuss once today's recorded usage reaches it. Clear the field to turn it off.</p>
            {usageLoading ? (
              <div className="muted small">Loading token usage…</div>
            ) : tokenReport ? (
              <div className="usage-report">
                <div className="section-label">This conversation</div>
                {Object.keys(tokenReport.conversation).length === 0 ? (
                  <p className="muted small">No tokens recorded yet in this conversation.</p>
                ) : (
                  <table className="usage-table">
                    <thead>
                      <tr>
                        <th>AI</th>
                        <th>Input</th>
                        <th>Output</th>
                        <th>Thinking</th>
                        <th>Cache</th>
                        <th>Total</th>
                      </tr>
                    </thead>
                    <tbody>
                      {members.map((m) => {
                        const u = tokenReport.conversation[m.id];
                        if (!u) return null;
                        return (
                          <tr key={m.id} className={`agent-${m.id}`}>
                            <td><span className="agent-name">{m.name}</span></td>
                            <td>{num(u.input_tokens)}</td>
                            <td>{num(u.output_tokens)}</td>
                            <td>{u.thinking_tokens ? num(u.thinking_tokens) : "—"}</td>
                            <td>{u.cache_read_tokens ? num(u.cache_read_tokens) : "—"}</td>
                            <td><b>{num(u.total_tokens)}</b></td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                )}

                <div className="section-label" style={{ marginTop: 16 }}>Today (all conversations)</div>
                {Object.keys(tokenReport.today).length === 0 ? (
                  <p className="muted small">No tokens recorded today.</p>
                ) : (
                  <table className="usage-table">
                    <thead>
                      <tr>
                        <th>AI</th>
                        <th>Input</th>
                        <th>Output</th>
                        <th>Thinking</th>
                        <th>Cache</th>
                        <th>Total</th>
                      </tr>
                    </thead>
                    <tbody>
                      {members.map((m) => {
                        const u = tokenReport.today[m.id];
                        if (!u) return null;
                        return (
                          <tr key={m.id} className={`agent-${m.id}`}>
                            <td><span className="agent-name">{m.name}</span></td>
                            <td>{num(u.input_tokens)}</td>
                            <td>{num(u.output_tokens)}</td>
                            <td>{u.thinking_tokens ? num(u.thinking_tokens) : "—"}</td>
                            <td>{u.cache_read_tokens ? num(u.cache_read_tokens) : "—"}</td>
                            <td><b>{num(u.total_tokens)}</b></td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                )}
              </div>
            ) : null}
            <div className="row end command-replay-launch">
              <FeatureSlot name="usage-actions" />
              {current && ownsChat && <button type="button" className="btn ghost" onClick={() => {
                setShowUsage(false);
                setReplayChat(current);
              }}>Replay command results</button>}
              <ScorecardButton conversation={current} members={members} agents={agents} />
              <button title="Close the Usage panel" className="btn primary" onClick={() => setShowUsage(false)}>
                Done
              </button>
            </div>
          </div>
        </div>
      )}
      {replayChat && replayChat === current && ownsChat && (
        <CommandReplay key={replayChat} conversation={replayChat} title={meta?.title ?? "Current chat"} events={events}
          onShow={event => { setReplayChat(null); openSearchResult(replayChat, event); }} onClose={() => setReplayChat(null)} />
      )}
      {showInbox && (
        <ApprovalInbox initialReview={typeof showInbox === "object" ? showInbox : null}
          waiting={inbox.waiting} failed={inbox.failed} agents={agents} onDecide={decideWaiting} onRefresh={inbox.refresh}
          onShow={(conversation, event) => { setShowInbox(false); openSearchResult(conversation, event); }} onClose={() => setShowInbox(false)} />
      )}
      {showCatchUp && (
        <CatchUpPanel offer={catchUp.offer} waiting={inbox.waiting?.total ?? 0} agents={agents}
          onShow={(conversation, event) => { setShowCatchUp(false); catchUp.dismiss(); openSearchResult(conversation, event); }}
          onWaiting={() => { setShowCatchUp(false); catchUp.dismiss(); inbox.refresh(); setShowInbox(true); }}
          onClose={() => { setShowCatchUp(false); catchUp.dismiss(); }} />
      )}
      {showMission && current && (
        <MissionPanel key={current} conversation={current} missions={mission.missions} failed={mission.failed} agents={agents}
          targets={composerTargets().to} workspace={meta?.workspace ?? null} autoRun={autoRunOn} busy={busy} waiting={waitingHere}
          onRefresh={mission.refresh} onWaiting={() => { setShowMission(false); inbox.refresh(); setShowInbox(true); }}
          onNight={() => { setShowMission(false); setShowNight(true); }} onClose={() => setShowMission(false)} />
      )}
      {showNight && (
        <NightShiftPanel key={current ?? ""} conversation={current} workspace={meta?.workspace ?? null} view={night.view} failed={night.failed} agents={agents}
          onRefresh={night.refresh} onOpen={(id) => { setShowNight(false); setCurrent(id); }} onClose={() => setShowNight(false)} />
      )}
      {showSearch && (
        <ConversationSearch agents={agents} current={current} onOpen={openSearchResult} onClose={() => setShowSearch(false)} />
      )}
      <FeaturePanels />
      {showPalette && (
        <div className="palette-backdrop" onClick={() => setShowPalette(false)}>
          <div className="palette-modal" onClick={(e) => e.stopPropagation()}>
            <div className="palette-input-wrap">
              <input
                ref={(el) => el?.focus()}
                className="palette-input"
                placeholder="Type a command or search actions… (Esc to exit)"
                value={paletteQuery}
                onChange={(e) => {
                  setPaletteQuery(e.target.value);
                  setPaletteIndex(0);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    setShowPalette(false);
                  } else if (e.key === "ArrowDown") {
                    e.preventDefault();
                    setPaletteIndex((i) => Math.min(filteredCommands.length - 1, i + 1));
                  } else if (e.key === "ArrowUp") {
                    e.preventDefault();
                    setPaletteIndex((i) => Math.max(0, i - 1));
                  } else if (e.key === "Enter") {
                    e.preventDefault();
                    if (filteredCommands[paletteIndex]) {
                      filteredCommands[paletteIndex].run();
                      setShowPalette(false);
                    }
                  }
                }}
              />
              <span className="palette-shortcut-badge">Esc</span>
            </div>
            <div className="palette-list">
              {filteredCommands.length === 0 ? (
                <div className="palette-empty">No matching actions found</div>
              ) : (
                filteredCommands.map((cmd, idx) => (
                  <button
                    key={cmd.id}
                    className={`palette-item ${idx === paletteIndex ? "active" : ""}`}
                    onClick={() => {
                      cmd.run();
                      setShowPalette(false);
                    }}
                    onMouseMove={() => setPaletteIndex(idx)}
                  >
                    <span>{cmd.name}</span>
                    {cmd.hint && <small>{cmd.hint}</small>}
                  </button>
                ))
              )}
            </div>
          </div>
        </div>
      )}
      <OllamaCard conversation={current} onChanged={refreshAgentsAfterPower}
        onAsk={current ? (text) => {
          // The AIs that need Ollama cannot answer this one.
          const to = composerTargets().to.filter((id) => !agents.some((agent) => agent.id === id && agent.local_power));
          if (!to.length) return Promise.reject(new Error("Choose a cloud AI in the message box first."));
          ownSendRef.current = true;
          return api.send(current, text, to, 1).then(showSentMessage);
        } : null} />
      {toast && <div className="toast">{toast}</div>}
      {IN_APP && <CleanupNotifications />}
      {IN_APP && getCurrentWebview().label === "main" && <PhoneLaunch />}
    </div>
  );
}
