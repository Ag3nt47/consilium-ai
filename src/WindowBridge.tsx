import { createContext, useContext, useLayoutEffect, useRef, useState } from "react";
import { WATCH_MS, createWindowBridge, previewDocumentPort, webkitPreviewFrame, type BridgeSources, type WindowBridge } from "./window-bridge.mjs";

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
  const outer = webkitPreviewFrame(src);
  const ownFile = useRef(true);

  useLayoutEffect(() => {
    let port: MessagePort | null = null;
    ownFile.current = true;
    setAsking(false);
    const live = createWindowBridge({
      send: (message) => {
        if (outer) port?.postMessage(message);
        else frame.current?.contentWindow?.postMessage(message, "*");
      },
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
        if (ownFile.current && allowedWindows.has(windowKey)) live.allow();
        else setAsking(true);
      },
    });
    bridge.current = live;
    const onMessage = (event: MessageEvent) => {
      if (!outer) {
        if (current.current && event.source && event.source === frame.current?.contentWindow) live.receive(event.data);
        return;
      }
      const next = previewDocumentPort(event, frame.current?.contentWindow, outer);
      if (!next) return;
      if (port) {
        // A local link or reload must not inherit the previous document's permission.
        port.close();
        allowedWindows.delete(windowKey);
        ownFile.current = false;
        live.reset();
        setAsking(false);
      }
      port = next;
      next.onmessage = (reply) => {
        if (port === next && current.current) live.receive(reply.data);
      };
    };
    window.addEventListener("message", onMessage);
    const timer = window.setInterval(() => live.tick(), WATCH_MS);
    return () => {
      window.removeEventListener("message", onMessage);
      window.clearInterval(timer);
      live.reset();
      port?.close();
      port = null;
      bridge.current = null;
    };
  }, [outer, windowKey]);

  const address = src ?? srcDoc ?? "";
  return (
    <>
      <iframe
        ref={frame}
        name={name}
        title={title}
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        src={outer ?? src}
        srcDoc={srcDoc}
        onLoad={() => {
          if (outer) return;
          // A second load of the address Consilium gave it means the window went somewhere by
          // itself: whatever is in the frame now is not the file that was allowed. A first load
          // changes nothing here, because the page's script has already spoken by the time
          // this fires, and its question must stay on screen.
          if (loaded.current === address) {
            allowedWindows.delete(windowKey);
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
            if (ownFile.current) allowedWindows.add(windowKey);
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
