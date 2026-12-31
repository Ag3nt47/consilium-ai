// One store for every switch the engine keeps in features.json. Settings, the Control Room and a
// feature's own panel all read it, so a switch turned in one place is turned in all of them.
import { useSyncExternalStore } from "react";
import { command, onSignal, sentence } from "./backend";
import { demoEngine, readFeatures, takeSwitch, type Capability } from "./capability-list.mjs";
import { FEATURES } from "./all";
export type { Capability } from "./capability-list.mjs";

interface Store { list: Capability[]; read: boolean; error: string; saving: Record<string, true>; failed: Record<string, string> }
let store: Store = { list: [], read: false, error: "", saving: {}, failed: {} };
const listeners = new Set<() => void>();
const change = (next: Partial<Store>) => { store = { ...store, ...next }; listeners.forEach((tell) => tell()); };
const without = <T,>(from: Record<string, T>, id: string) => { const { [id]: _gone, ...rest } = from; return rest; };

// The browser demo's switches are the ones the features here describe; a browser check may set
// `window.__consiliumCapabilities` before the page loads to try others.
let demo: ReturnType<typeof demoEngine> | null = null;
const demoSwitches = () => (demo ??= demoEngine((window as unknown as { __consiliumCapabilities?: unknown }).__consiliumCapabilities
  ?? FEATURES.flatMap((feature) => feature.capabilities ?? [])));
const listFeatures = command<object, unknown>("features_list", () => demoSwitches().list());
const setFeature = command<{ id: string; on: boolean }, unknown>("features_set", ({ id, on }) => demoSwitches().set(id, on));

let started = false, newest = 0;
export async function readCapabilities() {
  const mine = ++newest;
  try {
    const list = readFeatures(await listFeatures());
    if (mine === newest) change({ list, read: true, error: "" });
  } catch (error) {
    // Nothing is known, so nothing is shown as on.
    if (mine === newest) change({ list: [], read: true, error: sentence(error) });
  }
}
function start() {
  if (started) return;
  started = true;
  void readCapabilities();
  // The engine, the terminal or another window may change one too.
  onSignal("features", () => void readCapabilities());
}

/** Turns a switch. It shows its new state only once the engine has saved it. */
export async function setCapability(id: string, on: boolean): Promise<boolean> {
  if (store.saving[id]) return false;
  change({ saving: { ...store.saving, [id]: true }, failed: without(store.failed, id) });
  try {
    const answer = readFeatures(await setFeature({ id, on }));
    change({ list: takeSwitch(store.list, id, answer), saving: without(store.saving, id) });
    // What else the engine has to say is read afresh, and only the newest reading counts.
    void readCapabilities();
    return answer.find((entry) => entry.id === id)?.on === on;
  } catch (error) {
    change({ saving: without(store.saving, id), failed: { ...store.failed, [id]: sentence(error) } });
    return false;
  }
}

const subscribe = (tell: () => void) => { start(); listeners.add(tell); return () => { listeners.delete(tell); }; };
const read = () => store;
export function useCapabilities() { return useSyncExternalStore(subscribe, read); }

/** One switch. `known` is false until the engine has named it; until then it is off. */
export function useCapability(id: string) {
  const now = useCapabilities();
  const info = now.list.find((entry) => entry.id === id) ?? null;
  return {
    info, known: info !== null, read: now.read, on: info?.on ?? false,
    saving: Boolean(now.saving[id]), error: now.failed[id] ?? (info ? "" : now.error),
    set: (on: boolean) => setCapability(id, on),
  };
}
/** The same, once the engine has told its switches: for what happens as the app starts. */
export async function capabilityRead(id: string): Promise<boolean> {
  start();
  if (!store.read) await new Promise<void>((resolve) => { const stop = subscribe(() => { if (store.read) { stop(); resolve(); } }); });
  return capabilityOn(id);
}
/** Whether a switch is on, for code outside a component. */
export const capabilityOn = (id: string) => { start(); return store.list.some((entry) => entry.id === id && entry.on); };
