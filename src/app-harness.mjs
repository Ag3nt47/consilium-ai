// Wording, order and filtering for the App harness list in Settings. No React and no Tauri
// here, so it is tested with plain data (tests/app-harness.test.mjs).

/**
 * The doors into an app, most dependable first, as `app_harness.rs` names them. Screen control
 * is not one of them.
 */
export const DOORS = [
  { id: "scripting", label: "Its own scripting", about: "The app runs a script written in its own scripting language." },
  { id: "command-line", label: "Command line", about: "The app does one job from a command and then ends." },
  { id: "remote-control", label: "Remote control", about: "The running app listens for requests. Described only: Consilium has no command form for it." },
];

/** What the list can be narrowed to. */
export const SHOWS = [
  { id: "all", label: "All apps" },
  { id: "found", label: "Found on this computer" },
  { id: "missing", label: "Not found" },
];

export function doorLabel(id) {
  return DOORS.find((door) => door.id === id)?.label ?? String(id ?? "").replaceAll("-", " ");
}

export function doorAbout(id) {
  return DOORS.find((door) => door.id === id)?.about ?? "";
}

export function sourceLabel(source) {
  return source === "own" ? "Your own adapter" : "Built in";
}

export function stateLabel(adapter) {
  return adapter.found ? "Found" : "Not found";
}

/**
 * The version in words. An app that was found with no version says why: a program named by the
 * person's own adapter file is never started, even to ask.
 */
export function versionWords(adapter) {
  if (!adapter.found) return "";
  if (adapter.version) {
    return adapter.version_from === "folder" ? `version ${adapter.version}, read from its folder's name` : `version ${adapter.version}`;
  }
  return adapter.source === "own"
    ? "version not known: Consilium does not start a program that an adapter file names"
    : "version not known";
}

/** How far the command form was tried, said the same way wherever an adapter is shown. */
export function triedWords(adapter) {
  if (adapter.source === "own") return "Your own adapter: Consilium has not tried this command form.";
  if (adapter.tried === "ran") return "This command form was run on a real job when the adapter was written.";
  if (adapter.tried === "script-only") {
    return "A script for it was run with the app's own Python module when the adapter was written. The command line itself was not run.";
  }
  return "Written from the app's documentation. Not run when the adapter was written.";
}

/** The short mark beside the name for a form that has not been run, or nothing. */
export function triedMark(adapter) {
  if (adapter.unverified) return "Unverified";
  if (adapter.source === "own" || adapter.tried === "ran") return "";
  return adapter.tried === "script-only" ? "Command line not run" : "Not run";
}

/** Found apps first, built-in before the person's own, then by name. A new list. */
export function sortAdapters(adapters) {
  const rank = (adapter) => (adapter.found ? 0 : 2) + (adapter.source === "own" ? 1 : 0);
  return [...(adapters ?? [])].sort(
    (left, right) => rank(left) - rank(right) || String(left.name).localeCompare(String(right.name), "en", { sensitivity: "base" }),
  );
}

/** The adapters `show` keeps ("all", "found" or "missing") whose words hold every word of `text`. */
export function filterAdapters(adapters, { show = "all", text = "" } = {}) {
  const words = String(text).toLowerCase().split(/\s+/).filter(Boolean);
  return (adapters ?? []).filter((adapter) => {
    if (show === "found" && !adapter.found) return false;
    if (show === "missing" && adapter.found) return false;
    if (!words.length) return true;
    const hay = [adapter.id, adapter.name, doorLabel(adapter.door), ...(adapter.can ?? [])].join(" ").toLowerCase();
    return words.every((word) => hay.includes(word));
  });
}

/** One line under the heading: how many apps were found, and how many files were refused. */
export function summaryWords(view) {
  const adapters = view?.adapters ?? [];
  const found = adapters.filter((adapter) => adapter.found).length;
  const refused = view?.refused?.length ?? 0;
  const apps = `${found} of ${adapters.length} ${adapters.length === 1 ? "app" : "apps"} found on this computer.`;
  if (!refused) return apps;
  return `${apps} ${refused} adapter ${refused === 1 ? "file was" : "files were"} refused and ${refused === 1 ? "is" : "are"} not shown to any AI.`;
}

/** When the last look was taken, against `now` (both in milliseconds). */
export function lookedWords(scannedAt, now = Date.now()) {
  if (!Number.isFinite(scannedAt) || scannedAt <= 0) return "";
  const minutes = Math.floor(Math.max(0, now - scannedAt) / 60_000);
  if (minutes < 1) return "Looked a moment ago.";
  if (minutes < 60) return `Looked ${minutes} ${minutes === 1 ? "minute" : "minutes"} ago.`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `Looked ${hours} ${hours === 1 ? "hour" : "hours"} ago.`;
  const days = Math.floor(hours / 24);
  return `Looked ${days} ${days === 1 ? "day" : "days"} ago.`;
}

/** What stands in for the AIs' text when there is none. */
export function guidanceWords(view) {
  const text = String(view?.guidance ?? "").trim();
  return text || "No app was found, so the AIs are told nothing about apps.";
}
