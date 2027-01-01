// What a feature is. Every folder beside this file that holds a feature.tsx is found by itself
// (all.ts): its tiles stand in the Control Room, its commands are in Ctrl/Cmd+K, its buttons and
// settings appear in their slots. A new feature edits none of the window's shared files.
import type { ComponentType } from "react";
import type { AgentInfo, Council } from "../api";
import type { Capability } from "./capability-list.mjs";
import type { StationId, TileState } from "./tiles.mjs";
export type { StationId, TileState, StateKind } from "./tiles.mjs";

/** What the window itself knows, for tiles and slots. Plain values only: it is compared on every draw. */
export interface WindowFacts {
  /** Requests, commands and tool calls waiting for the person, in every conversation. */
  waiting: number;
  /** The open conversation's mission in a few words, while one runs. */
  mission: string | null;
  /** The night shift in a few words, while it has something to say. */
  night: string | null;
  nightRunning: boolean;
  /** Whether finished work is waiting to be read. */
  catchUp: boolean;
  discuss: boolean;
  /** Commands run without asking, in the open conversation or everywhere. */
  autoRun: boolean;
  /** Unknown until a chat grant was read successfully. */
  chatGrant: boolean | null;
  chatCapacity: boolean;
  linkOn: boolean;
  /** Linked computers that answer now, and all that are paired. */
  linkConnected: number;
  linkPaired: number;
  workspaceOpen: boolean;
  /** A newer version, when there is one. */
  update: string | null;
  theme: string;
}

export interface FeatureContext {
  inApp: boolean;
  conversation: string | null;
  agents: readonly AgentInfo[];
  members: readonly AgentInfo[];
  council: Council | null;
  /** The project folder the open conversation works in. */
  workspace: string | null;
  busy: boolean;
  /** The AIs answering right now, by id. */
  speaking: readonly string[];
  facts: WindowFacts;
  /** Opens one of the features' own panels, by the name it has in `panels` or `drawers`. */
  open(panel: string): void;
  close(panel: string): void;
  isOpen(panel: string): boolean;
  /** Runs one of the window's own commands (the ids of Ctrl/Cmd+K), such as "mission". */
  run(command: string): void;
  openSettings(pane?: SettingsPane | string): void;
  /** Puts text in the message box and focuses it. Never sends. */
  offerDraft(text: string): void;
  /** Adds files to the message being written, as pasting them would. Never sends. */
  attachFiles(files: File[]): Promise<void>;
  /**
   * Sends as the person's own message. Call it only from the person's own click or key press, never
   * from a timer, an effect or an engine event: a feature must not speak for the person unasked.
   */
  send(text: string, to?: string[]): Promise<void>;
  /** Shows what went wrong in the window's error strip. */
  fail(message: string): void;
  /** Explicit user confirmation only. This action cannot grant any permissions. */
  stopAutomation(scope: import("./live-monitor/automation.mjs").AutomationScope, conversation: string): Promise<void>;
  toast(message: string): void;
}

export interface PaletteCommand { id: string; name: string; hint?: string; run: () => void }
export type SlotName = "sidebar-attention" | "sidebar-foot" | "council-links" | "topbar-status" | "topbar-tools" | "composer-actions" | "usage-actions";
export type SettingsPane = "appearance" | "access" | "council" | "tools" | "voice-packs" | "model-packs" | "connections" | "application";

export interface SlotEntry {
  id: string;
  label: string;
  /** Shown when the pointer rests on it. */
  title: string;
  /** False hides it. */
  when?: (ctx: FeatureContext) => boolean;
  /** A few characters beside the label, such as a count. */
  badge?: (ctx: FeatureContext) => string | null;
  /** A button that stays switched on. */
  pressed?: (ctx: FeatureContext) => boolean;
  run?: (ctx: FeatureContext) => void;
  /** Draws the entry itself instead of the button, for one that needs more than a label. */
  render?: ComponentType<{ ctx: FeatureContext }>;
}

/** One instrument of the Control Room. */
export interface Tile {
  id: string;
  title: string;
  /** What it does, in one or two plain sentences. */
  note: string;
  station: StationId;
  /** Lower stands earlier in its station; 500 when left out. */
  order?: number;
  /** Other words a person may type to find it. */
  keywords?: string;
  /** The engine switch behind it. The tile then shows and turns that switch. */
  capability?: string;
  /**
   * What it is doing, worked out from what the window knows. For something only the feature knows,
   * call `reportTile(id, state)` (tile-reports.ts) from `start` instead.
   */
  state?: (ctx: FeatureContext) => TileState | null;
  /** The panel it opens, by its name in `panels` or `drawers`. */
  panel?: string;
  /** What it opens when that is not a panel of its own. */
  open?: (ctx: FeatureContext) => void;
  /** The verb on its button. "Open" when left out. */
  openLabel?: string;
  /** It works in the window behind the Control Room, which then closes. */
  leaves?: boolean;
  /** More to read or set, drawn in the Control Room beside the note while the tile is chosen. */
  detail?: ComponentType<{ ctx: FeatureContext }>;
}

export interface PanelProps { ctx: FeatureContext; onClose: () => void }
export interface Feature {
  /** Lower-case words joined by dashes, equal to the folder's name. */
  id: string;
  title: string;
  /** Lower comes earlier; 500 when left out, and equals stand by id. */
  order?: number;
  tiles?: readonly Tile[];
  /** Commands for Ctrl/Cmd+K beyond the ones its tiles already give. */
  palette?: (ctx: FeatureContext) => PaletteCommand[];
  slots?: Partial<Record<SlotName, SlotEntry[]>>;
  /**
   * Something in one of the Settings panes. A switch of the engine needs none of this: it is drawn
   * in its pane by itself. Name it as `capability` to draw it here instead.
   */
  settings?: { pane: SettingsPane; order?: number; capability?: string; render: ComponentType<{ ctx: FeatureContext }> }[];
  /** A Settings pane of its own. */
  settingsPane?: { id: string; title: string; order?: number; render: ComponentType<{ ctx: FeatureContext }> };
  /** Made with later(), so their code is read when they are first opened. */
  panels?: Record<string, ComponentType<PanelProps>>;
  drawers?: Record<string, ComponentType<PanelProps>>;
  personas?: { id: string; label: string; hint: string; brief: string }[];
  /** The engine's switches this feature is about, as the browser demo lists them. In the app the engine's own list counts. */
  capabilities?: readonly Omit<Capability, "on">[];
  /** Runs once when the window opens, to listen for signals. It may return how to stop. */
  start?: () => void | (() => void);
  /** `?<param>=1` in the browser demo opens this panel at load. */
  demoOpen?: { param: string; panel: string };
}

export const defineFeature = (feature: Feature) => feature;
