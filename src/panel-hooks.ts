// What the window keeps watching for panels that are not open. The panels themselves are read when
// they are first opened (later.tsx).
import { useCallback, useEffect, useRef, useState } from "react";
import { api, onEvent } from "./api";
import type { WaitingApprovals } from "./approval-inbox.mjs";
import type { Mission } from "./mission.mjs";
import { clockNow, type NightShift } from "./night-shift.mjs";

/** A burst of messages is read once, a moment after it ends. */
const SETTLE_MS = 700;
/** Items also leave by themselves: they go stale, or another window answers them. */
const REFRESH_MS = 60_000;

/** What waits for the person in every conversation, kept up to date while the app is open. */
export function useWaitingApprovals(): { waiting: WaitingApprovals | null; refresh: () => void; failed: string } {
  const [waiting, setWaiting] = useState<WaitingApprovals | null>(null);
  const [failed, setFailed] = useState("");
  const timer = useRef<number | undefined>(undefined);
  const newest = useRef(0);
  const read = useCallback(() => {
    const mine = ++newest.current;
    api.waitingApprovals()
      .then((next) => { if (mine === newest.current) { setWaiting(next); setFailed(""); } })
      .catch((error) => { if (mine === newest.current) setFailed(String(error)); });
  }, []);
  const refresh = useCallback(() => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(read, SETTLE_MS);
  }, [read]);
  useEffect(() => {
    read();
    // Its own function each time: a development remount removes the first subscription after adding the second.
    const stop = onEvent(() => refresh());
    const every = window.setInterval(read, REFRESH_MS);
    return () => {
      void stop.then((unlisten) => unlisten());
      window.clearInterval(every);
      window.clearTimeout(timer.current);
      newest.current += 1;
    };
  }, [read, refresh]);
  return { waiting, refresh, failed };
}

/** The open conversation's missions, read again when Consilium or the person writes there. */
export function useMissions(conversation: string | null): { missions: Mission[]; failed: string; refresh: () => Promise<void> } {
  const [found, setFound] = useState<{ conversation: string | null; missions: Mission[]; failed: string }>({ conversation: null, missions: [], failed: "" });
  const newest = useRef(0);
  const refresh = useCallback(async () => {
    const mine = ++newest.current;
    if (!conversation) return;
    const next = await api.missions(conversation).then((missions) => ({ missions, failed: "" }), (error) => ({ missions: [], failed: String(error) }));
    if (mine === newest.current) setFound({ conversation, ...next });
  }, [conversation]);
  useEffect(() => {
    void refresh();
    const stop = onEvent((event) => {
      if (event.conversation === conversation && (event.sender === "human" || event.kind === "system")) void refresh();
    });
    return () => { newest.current += 1; void stop.then((unlisten) => unlisten()); };
  }, [conversation, refresh]);
  // Never the last conversation's missions while this one's are read.
  return found.conversation === conversation ? { missions: found.missions, failed: found.failed, refresh } : { missions: [], failed: "", refresh };
}

/** The night shift as it is now. It also tells Consilium what time it is for the person. */
export function useNightShift(): { view: NightShift | null; failed: string; refresh: () => Promise<void> } {
  const [view, setView] = useState<NightShift | null>(null);
  const [failed, setFailed] = useState("");
  const newest = useRef(0);
  const refresh = useCallback(async () => {
    const mine = ++newest.current;
    try {
      const next = await api.nightShift(clockNow());
      if (mine === newest.current) { setView(next); setFailed(""); }
    } catch (error) {
      if (mine === newest.current) setFailed(String(error));
    }
  }, []);
  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), 60_000);
    // A job's start, review and end each leave a note.
    const stop = onEvent((event) => { if (event.kind === "system") void refresh(); });
    return () => { window.clearInterval(timer); void stop.then((unlisten) => unlisten()); };
  }, [refresh]);
  return { view, failed, refresh };
}
