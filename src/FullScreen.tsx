import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { api, IN_APP, onFullScreen } from "./api";
import { OS } from "./platform";

// macOS has its own full screen, with its menu bar and Dock at the edges.
const AVAILABLE = IN_APP && OS === "windows";

const run = (action: "toggle" | "exit" | "minimize" | "close") => void api.fullScreen(action).catch(() => undefined);

export function FullScreenButton() {
  if (!AVAILABLE) return null;
  return (
    <button type="button" className="btn ghost compact-action" onClick={() => run("toggle")}
      title="Full screen (F11). Move the pointer to the top edge for the window controls, or to the bottom edge for the taskbar"
      aria-label="Full screen">
      <span className="topbar-action-icon" aria-hidden="true">⛶</span>
      <span className="topbar-action-label">Full screen</span>
    </button>
  );
}

/** F11, and the window controls that the top edge shows in full screen. */
export function FullScreenControls() {
  const [shown, setShown] = useState(false);

  useEffect(() => {
    if (!AVAILABLE) return;
    let live = true;
    let stop: (() => void) | undefined;
    // Asking also starts following the pointer when Consilium opened in full screen.
    void onFullScreen((state) => { if (live) setShown(state.on && state.controls); })
      .then((unlisten) => {
        if (!live) return unlisten();
        stop = unlisten;
        void api.fullScreen("state").catch(() => undefined);
      });
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "F11" || event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
      event.preventDefault();
      if (!event.repeat) run("toggle");
    };
    window.addEventListener("keydown", onKey);
    return () => {
      live = false;
      stop?.();
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  if (!AVAILABLE) return null;
  return createPortal(
    <div className={`full-screen-controls${shown ? " shown" : ""}`} role="toolbar" aria-label="Window controls" aria-hidden={!shown}>
      <span>Consilium</span>
      <button type="button" title="Minimise" aria-label="Minimise" onClick={() => run("minimize")}>&#x2013;</button>
      <button type="button" title="Leave full screen (F11)" aria-label="Leave full screen" onClick={() => run("exit")}>&#x2750;</button>
      <button type="button" className="close" title="Close" aria-label="Close" onClick={() => run("close")}>&#x2715;</button>
    </div>,
    document.body,
  );
}
