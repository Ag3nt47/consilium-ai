import { createContext, useContext, useEffect, useRef, useState } from "react";
import { WATCH_MS, createWindowBridge, createWindowLine, fromOpenAddress, type BridgeSources, type WindowBridge } from "./window-bridge.mjs";
import windowPort from "../src-tauri/src/window_port.js?raw";

/** The live data and the two ways back that a window made by an AI may use; null: no bridge. */
export const WindowBridgeContext = createContext<BridgeSources | null>(null);

// Windows the person allowed, for this run of the app: "conversation:path". An AI edits its
// window many times; asking again after every edit would teach the person to stop reading it.
const allowedWindows = new Set<string>();

/** The browser demo has no native side to add the port script, so it goes in here. */
const withPort = (html: string) => html.replace(/^(\s*<!doctype html>)?/i, (start) => `${start}<script>${windowPort}</script>`);

/**
 * An AI-made window (a project's HTML file) with the bridge attached. A port is taken only from
 * this frame's own window, so a web page open in another pane cannot use it.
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
  const [asking, setAsking] = useState(false);
  const key = useRef(windowKey);
  key.current = windowKey;
  const address = useRef("");
  address.current = src ?? srcDoc ?? "";
  const served = useRef(src);
  served.current = src;
  // Whether the frame still shows the file Consilium opened, so an Allow may be remembered for it.
  const ownFile = useRef(true);
  const opened = useRef<string | null>(null);

  useEffect(() => {
    const live = createWindowBridge({
      send: (message) => line.send(message),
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
        if (ownFile.current && allowedWindows.has(key.current)) live.allow();
        else setAsking(true);
      },
    });
    const line = createWindowLine({
      onMessage: (data) => { if (current.current) live.receive(data); },
      // Whatever is in the frame now is not the document that was allowed.
      onAway: () => {
        allowedWindows.delete(key.current);
        ownFile.current = false;
        live.reset();
        setAsking(false);
      },
    });
    bridge.current = live;
    const onMessage = (event: MessageEvent) => {
      if (!event.source || event.source !== frame.current?.contentWindow) return;
      if (event.data?.consiliumPort !== 1 || event.ports.length !== 1) return;
      // The browser demo has no page around the document, so no address to compare.
      if (served.current !== undefined && !fromOpenAddress(event.data.address, served.current)) return;
      if (opened.current !== address.current) {
        // An Allow given to a page the window went to is not one for the file itself.
        if (!ownFile.current) { live.reset(); setAsking(false); }
        ownFile.current = true;
      }
      opened.current = address.current;
      line.connect(event.ports[0], address.current);
    };
    window.addEventListener("message", onMessage);
    const timer = window.setInterval(() => live.tick(), WATCH_MS);
    return () => {
      window.removeEventListener("message", onMessage);
      window.clearInterval(timer);
      line.close();
      bridge.current = null;
    };
  }, []);

  return (
    <>
      <iframe
        ref={frame}
        name={name}
        title={title}
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        src={src}
        srcDoc={srcDoc === undefined ? undefined : withPort(srcDoc)}
      />
      {asking && (
        <div className="window-bridge-ask" role="alertdialog" aria-label="This window asks for live data">
          <span>This window asks for your task list, what the AIs are doing, what is running and this computer's load.</span>
          <button type="button" className="primary" onClick={() => {
            if (ownFile.current) allowedWindows.add(key.current);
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
