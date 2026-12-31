// How a feature talks to the engine without touching api.ts or demo.ts. Each command is written
// once, with the answer the browser demo gives for it, so no command is ever without one.
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { IN_APP } from "../api";
import { SIGNAL_EVENT, createSignalBus } from "./signal-bus.mjs";

type Answer<Args extends object, Result> = (args: Args) => Result | Promise<Result>;

/**
 * An engine command.
 *
 *     export const thingReport = command<{ conversation: string }, ThingReport>("thing_report", () => DEMO_REPORT);
 *     const report = await thingReport({ conversation });
 *
 * In the app this calls the engine. In a browser, and while the app plays its demo, `demo` answers
 * instead. What a demo cannot honestly show (it would run something, or reach a network) should
 * throw a plain sentence there.
 */
export function command<Args extends object, Result>(name: string, demo: Answer<Args, Result>) {
  return async (args: Args = {} as Args): Promise<Result> => (IN_APP ? invoke<Result>(name, args as Record<string, unknown>) : demo(args));
}

const bus = createSignalBus();
let listening = false;
function startListening() {
  if (listening) return;
  listening = true;
  if (IN_APP) {
    listen<{ topic: string; payload: unknown }>(SIGNAL_EVENT, (event) => bus.deliver(event.payload))
      .catch((error) => { listening = false; console.error("Consilium's signals could not be heard.", error); });
  } else if (typeof window !== "undefined") {
    // A browser check sends a signal as the engine would: window.__consiliumSignal("topic", {...}).
    (window as unknown as { __consiliumSignal: (topic: string, payload?: unknown) => number }).__consiliumSignal =
      (topic, payload) => bus.deliver({ topic, payload });
  }
}

/** Hears one topic of `consilium://signal`, or every one below it with "name/*". Returns the way to stop. */
export function onSignal<Payload = unknown>(topic: string, hear: (payload: Payload, topic: string) => void): () => void {
  startListening();
  return bus.on(topic, hear as (payload: unknown, topic: string) => void);
}

/** The same for a component. `hear` may change on every draw; the subscription stays. */
export function useSignal<Payload = unknown>(topic: string, hear: (payload: Payload) => void) {
  const latest = useRef(hear);
  useEffect(() => { latest.current = hear; });
  useEffect(() => onSignal<Payload>(topic, (payload) => latest.current(payload)), [topic]);
}

/**
 * An answer of the engine that is read again when it signals `topic`. A slow old answer never
 * replaces a newer one, and a failed read keeps what was there and says why. When `deps` change it
 * is another question (another conversation, say), so the answer to the old one is gone at once.
 */
export function useEngine<Result>(read: () => Promise<Result>, topic?: string, deps: readonly unknown[] = []) {
  const [found, setFound] = useState<{ of: unknown; data: Result | null; error: string; loading: boolean }>({ of: null, data: null, error: "", loading: true });
  const newest = useRef(0);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const ask = useCallback(read, deps);
  const refresh = useCallback(async () => {
    const mine = ++newest.current;
    const kept = (now: typeof found) => (now.of === ask ? now : { data: null, error: "" });
    setFound((now) => ({ ...kept(now), of: ask, loading: true }));
    try {
      const data = await ask();
      if (mine === newest.current) setFound({ of: ask, data, error: "", loading: false });
    } catch (error) {
      if (mine === newest.current) setFound((now) => ({ data: now.data, of: ask, error: sentence(error), loading: false }));
    }
  }, [ask]);
  useEffect(() => {
    void refresh();
    const stop = topic ? onSignal(topic, () => void refresh()) : undefined;
    return () => { newest.current += 1; stop?.(); };
  }, [refresh, topic]);
  const { data, error, loading } = found.of === ask ? found : { data: null, error: "", loading: true };
  return { data, error, loading, refresh };
}

/** What went wrong, as a person reads it: the engine sends plain sentences, a thrown Error adds its name. */
export const sentence = (error: unknown) => (error instanceof Error ? error.message : String(error));
