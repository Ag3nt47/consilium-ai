import { createContext, useContext, useEffect, useRef, useState } from "react";
import { WATCH_MS, createWindowBridge, type BridgeSources, type WindowBridge } from "./window-bridge.mjs";

/** The live data and the two ways back that a window made by an AI may use; null: no bridge. */
export const WindowBridgeContext = createContext<BridgeSources | null>(null);

// Windows the person allowed, for this run of the app: "conversation:path". An AI edits its
// window many times; asking again after every edit would teach the person to stop reading it.
const allowedWindows = new Set<string>();

/**
 * An AI-made window (a project's HTML file) with the bridge attached. Messages are taken only
 * from this frame's own window, so a web page open in another pane cannot use it.
 */
export function BridgedFrame({ windowKey, name, title, src, srcDoc }: {
  /** Which window this is, for remembering the person's Allow: "conversation:path". */
  windowKey: string;
  name?: string;
  title: string;
  src?: string;
  srcDoc?: string;
}) {
  const sources = useContext(WindowBridgeContext);
  const current = useRef(sources);
  current.current = sources;
  const frame = useRef<HTMLIFrameElement>(null);
  const bridge = useRef<WindowBridge | null>(null);
  const loaded = useRef<string | null>(null);
  const [asking, setAsking] = useState(false);
  const key = useRef(windowKey);
  key.current = windowKey;

  useEffect(() => {
    const live = createWindowBridge({
      send: (message) => frame.current?.contentWindow?.postMessage(message, "*"),
      sources: {
        tasks: () => current.current?.tasks() ?? [],
        ais: () => current.current?.ais() ?? [],
        running: () => current.current?.running() ?? [],
        computer: () => current.current?.computer() ?? null,
        applyTask: (op) => current.current?.applyTask(op),
        say: (text) => current.current?.say(text),
      },
      // The person clicked in this window and has not clicked anywhere else since.
      working: () => document.activeElement === frame.current,
      onAsk: () => {
        if (allowedWindows.has(key.current)) live.allow();
        else setAsking(true);
      },
    });
    bridge.current = live;
    const onMessage = (event: MessageEvent) => {
      if (current.current && event.source && event.source === frame.current?.contentWindow) live.receive(event.data);
    };
    window.addEventListener("message", onMessage);
    const timer = window.setInterval(() => live.tick(), WATCH_MS);
    return () => {
      window.removeEventListener("message", onMessage);
      window.clearInterval(timer);
      bridge.current = null;
    };
  }, []);

  const address = src ?? srcDoc ?? "";
  return (
    <>
      <iframe
        ref={frame}
        name={name}
        title={title}
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        src={src}
        srcDoc={srcDoc}
        onLoad={() => {
          // A second load of the address Consilium gave it means the window went somewhere by
          // itself: whatever is in the frame now is not the file that was allowed. A first load
          // changes nothing here, because the page's script has already spoken by the time
          // this fires, and its question must stay on screen.
          if (loaded.current === address) {
            allowedWindows.delete(key.current);
            bridge.current?.reset();
            setAsking(false);
          }
          loaded.current = address;
        }}
      />
      {asking && (
        <div className="window-bridge-ask" role="alertdialog" aria-label="This window asks for live data">
          <span>This window asks for your task list, what the AIs are doing, what is running and this computer's load.</span>
          <button type="button" className="primary" onClick={() => {
            allowedWindows.add(key.current);
            setAsking(false);
            bridge.current?.allow();
          }}>Allow</button>
          <button type="button" onClick={() => {
            setAsking(false);
            bridge.current?.refuse();
          }}>Not now</button>
        </div>
      )}
    </>
  );
}
