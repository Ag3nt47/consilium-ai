// Settings → App and updates → Demo reloads the window with ?demo=trex or ?demo=anime. For that one
// page the app runs on its built-in sample data and a script, exactly as the browser demo does:
// it asks the real app nothing, and it must not leave a trace in what the app has stored. This
// file is loaded before anything else so that is true from the first line.
export const IN_SHELL = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const query = typeof window !== "undefined" ? new URLSearchParams(window.location.search) : new URLSearchParams();
/** The demo this page was opened to play, if any. */
export const DEMO_TOUR = ["trex", "anime"].find((name) => name === query.get("demo")) ?? null;

if (IN_SHELL && DEMO_TOUR) {
  // Nothing stored is read, and nothing is written: preferences, routines, drafts and the rest
  // are exactly as they were when the demo closes.
  Storage.prototype.getItem = () => null;
  Storage.prototype.setItem = () => undefined;
  Storage.prototype.removeItem = () => undefined;
  Storage.prototype.clear = () => undefined;
  Storage.prototype.key = () => null;
}

const RETURN_KEY = "consilium.demo-return";

/**
 * Opens the demo in this window. The page reloads; the AIs' own work carries on untouched.
 * The open conversation and any unsent message are noted first, so closing the demo returns to
 * them however long it played. The note waits untouched: the demo page reads and writes nothing.
 */
export function playDemo(conversation = null, draft = "", demo = "trex") {
  try { sessionStorage.setItem(RETURN_KEY, JSON.stringify({ conversation, draft })); } catch { /* the app still opens, on its first conversation */ }
  window.location.search = `?demo=${demo}`;
}

/** Where the person was before the demo, read once when the app loads again; null otherwise. */
export function takeDemoReturn() {
  if (typeof sessionStorage === "undefined" || DEMO_TOUR) return null;
  try {
    const raw = sessionStorage.getItem(RETURN_KEY);
    if (!raw) return null;
    sessionStorage.removeItem(RETURN_KEY);
    const note = JSON.parse(raw);
    return { conversation: typeof note?.conversation === "string" ? note.conversation : null, draft: typeof note?.draft === "string" ? note.draft : "" };
  } catch {
    return null;
  }
}

/** Closes the demo and loads the app again as it was. */
export function closeDemo() {
  window.location.search = "";
}
