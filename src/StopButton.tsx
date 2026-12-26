import { useEffect, useRef, useState } from "react";
import { api, type StopState } from "./api";

const NONE: StopState = { stopped: false, everywhere: false, linked: 0 };

/** Whether this chat's AIs are held by Stop; asked again when a turn or a message changes it. */
export function useStopState(conversation: string | null, busy: boolean, latest: string | undefined) {
  const [state, setState] = useState<StopState>(NONE);
  const shown = useRef(conversation);
  useEffect(() => {
    if (shown.current !== conversation) setState(NONE);
    shown.current = conversation;
    if (!conversation) return;
    let live = true;
    api.stopState(conversation).then((next) => live && setState(next)).catch(() => undefined);
    return () => { live = false; };
  }, [conversation, busy, latest]);
  async function stop(everywhere: boolean) {
    if (!conversation) return;
    const next = await api.stopChat(conversation, everywhere);
    if (shown.current === conversation) setState(next);
  }
  return { state, stop };
}

/**
 * Stop ends every AI in the chat on this computer and keeps them stopped. After that it reads
 * "Stop all", which does the same on the linked computers in the chat.
 */
export function StopButton({ state, busy, stop, onError }: {
  state: StopState;
  busy: boolean;
  stop: (everywhere: boolean) => Promise<void>;
  onError: (error: unknown) => void;
}) {
  const all = state.stopped && !state.everywhere && state.linked > 0;
  if (!all && (!busy || state.stopped)) return null;
  return (
    <button
      className="btn stop"
      onClick={() => stop(all).catch(onError)}
      title={all ? "Stop the AIs in this chat on every linked computer too" : "Stop every AI in this chat now"}
    >
      {all ? "Stop all" : "Stop"}
    </button>
  );
}

export function StoppedNote({ state, busy }: { state: StopState; busy: boolean }) {
  if (!state.stopped) return null;
  const here = busy ? "Stopping." : "Stopped.";
  // A linked computer that is off or out of reach only hears it once it is back.
  const linked = state.everywhere && state.linked > 0 ? " Your linked computers were told to stop too." : "";
  return <div className="stopped-note muted small" role="status">{here}{linked} The AIs wait until you write, approve or run something.</div>;
}
