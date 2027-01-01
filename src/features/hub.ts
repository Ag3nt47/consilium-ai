// The features' view of the window. App.tsx feeds it once (useFeatureHub); every slot, tile and
// panel reads it from here, so none of them needs a prop or a line in App.tsx.
import { useEffect, useSyncExternalStore } from "react";
import { FEATURES } from "./all";
import { attempt } from "./guard";
import { mergeCommands, tileCommands } from "./palette.mjs";
import type { FeatureContext, PaletteCommand, Tile, WindowFacts } from "./registry";
import { chooseSettingsPane } from "./settings-pane";

export const ROOM = "control-room";

/** What App.tsx hands over. The functions may be new on every draw; the values are compared. */
export interface HubInput extends Omit<FeatureContext, "open" | "close" | "isOpen" | "run" | "openSettings" | "facts" | "speaking"> {
  speaking: readonly string[];
  facts: WindowFacts;
  /** The window's own commands, read when one is run. */
  commands: () => readonly PaletteCommand[];
  /** Ways in that are not commands: the Local AIs window and the like. */
  openers: Record<string, () => void>;
}

let input: HubInput | null = null;
let openPanels: readonly string[] = [];
const listeners = new Set<() => void>();
const tellAll = () => listeners.forEach((tell) => tell());

const actions: Pick<FeatureContext, "open" | "close" | "isOpen" | "run" | "openSettings" | "offerDraft" | "attachFiles" | "send" | "fail" | "toast" | "stopAutomation"> = {
  open(panel) {
    if (openPanels.includes(panel)) return;
    openPanels = [...openPanels, panel];
    refresh();
  },
  close(panel) {
    if (!openPanels.includes(panel)) return;
    openPanels = openPanels.filter((open) => open !== panel);
    refresh();
  },
  isOpen: (panel) => openPanels.includes(panel),
  run(id) {
    const own = input?.openers[id] ?? input?.commands().find((command) => command.id === id)?.run;
    if (own) own();
    else input?.fail(`There is no command called ${id}.`);
  },
  openSettings(pane) {
    if (pane) chooseSettingsPane(pane);
    actions.run("settings");
  },
  offerDraft: (text) => input?.offerDraft(text),
  attachFiles: (files) => (input ? input.attachFiles(files) : Promise.reject(new Error("The window is not ready."))),
  send: (text, to) => (input ? input.send(text, to) : Promise.reject(new Error("The window is not ready."))),
  stopAutomation: (scope, conversation) => input
    ? input.stopAutomation(scope, conversation)
    : Promise.reject(new Error("The window is not ready.")),
  fail: (message) => input?.fail(message),
  toast: (message) => input?.toast(message),
};

const NO_FACTS: WindowFacts = { waiting: 0, mission: null, night: null, nightRunning: false, catchUp: false, discuss: false, autoRun: false, chatGrant: null, chatCapacity: false, linkOn: false, linkConnected: 0, linkPaired: 0, workspaceOpen: false, update: null, theme: "" };
let context: FeatureContext = {
  inApp: false, conversation: null, agents: [], members: [], council: null, workspace: null, busy: false, speaking: [], facts: NO_FACTS, ...actions,
};
function refresh() { context = { ...context }; tellAll(); }

const same = (a: object, b: object) => {
  const keys = Object.keys(b) as (keyof typeof b)[];
  return keys.every((key) => Object.is((a as typeof b)[key], b[key]));
};

/** Opens what a tile stands for: its panel, or whatever it opens instead. */
export function openTile(tile: Tile) {
  if (tile.leaves) actions.close(ROOM);
  if (tile.panel) actions.open(tile.panel);
  else tile.open?.(context);
}

const subscribe = (tell: () => void) => { listeners.add(tell); return () => { listeners.delete(tell); }; };
const readContext = () => context;
export function useFeatureContext() { return useSyncExternalStore(subscribe, readContext); }
export function useOpenPanels() { useFeatureContext(); return openPanels; }

const roomCommand: PaletteCommand = {
  id: ROOM, name: "Control Room", hint: "Every capability in one place: what is on, working or needs you", run: () => actions.open(ROOM),
};

/**
 * Called once, by App. It returns the way to add the features' commands to the window's own, and
 * App is not drawn again when a feature changes: only the slots and panels that show it are.
 */
export function useFeatureHub(next: HubInput) {
  const speakingKey = next.speaking.join(",");
  // One effect, after every draw: the functions are always the newest, and readers are told only
  // when a value they could show is a different one.
  useEffect(() => {
    input = next;
    const values = {
      inApp: next.inApp, conversation: next.conversation, agents: next.agents, members: next.members, council: next.council,
      workspace: next.workspace, busy: next.busy,
      speaking: context.speaking.join(",") === speakingKey ? context.speaking : next.speaking,
      facts: same(context.facts, next.facts) ? context.facts : next.facts,
    };
    if (same(context, values)) return;
    context = { ...context, ...values };
    tellAll();
  });
  useEffect(() => {
    const stops = FEATURES.map((feature) => attempt(`Starting ${feature.id}`, () => feature.start?.(), undefined));
    if (!next.inApp) {
      const params = new URLSearchParams(window.location.search);
      for (const { demoOpen } of FEATURES) if (demoOpen && params.get(demoOpen.param) === "1") actions.open(demoOpen.panel);
    }
    return () => { for (const stop of stops) attempt("Stopping a feature", () => stop?.(), undefined); };
    // Once, for as long as the window is open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return withFeatures;
}

/** The window's commands with the features' among them, as they are at this moment. */
function withFeatures(own: readonly PaletteCommand[]) {
  return mergeCommands(own, [roomCommand], FEATURES.flatMap((feature) =>
    [...tileCommands(feature.tiles ?? [], openTile), ...attempt(`The commands of ${feature.id}`, () => feature.palette?.(context) ?? [], [])]));
}
