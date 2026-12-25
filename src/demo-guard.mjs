// Settings → App and updates → Play the demo reloads the window with ?demo=trex. For that one
// page the app runs on its built-in sample data and a script, exactly as the browser demo does:
// it asks the real app nothing, and it must not leave a trace in what the app has stored. This
// file is loaded before anything else so that is true from the first line.
export const IN_SHELL = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const query = typeof window !== "undefined" ? new URLSearchParams(window.location.search) : new URLSearchParams();
/** The demo this page was opened to play, if any. */
export const DEMO_TOUR = query.get("demo") === "trex" ? "trex" : null;

if (IN_SHELL && DEMO_TOUR) {
  // Nothing stored is read, and nothing is written: preferences, routines, drafts and the rest
  // are exactly as they were when the demo closes.
  Storage.prototype.getItem = () => null;
  Storage.prototype.setItem = () => undefined;
  Storage.prototype.removeItem = () => undefined;
  Storage.prototype.clear = () => undefined;
  Storage.prototype.key = () => null;
}

/** Opens the demo in this window. The page reloads; the AIs' own work carries on untouched. */
export function playDemo() {
  window.location.search = "?demo=trex";
}

/** Closes the demo and loads the app again as it was. */
export function closeDemo() {
  window.location.search = "";
}
