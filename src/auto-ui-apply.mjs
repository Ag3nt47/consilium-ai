// Applies a staged screen-only update by itself, at a moment that can't interrupt the human.
// The open conversation and the unsent draft are carried across the reload in sessionStorage.

/** How long the human must leave keyboard and mouse alone before the screen reloads. */
export const IDLE_MS = 4000;
/** A saved resume point older than this belongs to some earlier reload and is ignored. */
export const RESUME_MAX_AGE_MS = 120_000;
export const RESUME_KEY = "consilium.ui-resume.v1";

/**
 * Whether now is a safe moment: automatic apply is on, a screen update is staged, no update is
 * already running, no dialog is open, the human isn't typing in a field whose text a reload
 * would lose (the main draft is saved, so it doesn't count), they aren't scrolled up reading
 * earlier messages, and they've been idle long enough.
 */
export function readyToApply({ enabled, staged, updating, dialogOpen, editingOther, reading, idleMs }) {
  return Boolean(enabled && staged && !updating && !dialogOpen && !editingOther && !reading && idleMs >= IDLE_MS);
}

/** Saves where the human was, so the reloaded screen opens the same conversation and draft. */
export function saveResume(storage, { conversation, draft, version }, now = Date.now()) {
  try {
    storage.setItem(RESUME_KEY, JSON.stringify({ conversation, draft, version, at: now }));
    return true;
  } catch {
    return false;
  }
}

/** Reads and removes the resume point; null when there is none or it is stale or malformed. */
export function takeResume(storage, now = Date.now()) {
  let raw = null;
  try {
    raw = storage.getItem(RESUME_KEY);
    storage.removeItem(RESUME_KEY);
  } catch {
    return null;
  }
  if (!raw) return null;
  try {
    const r = JSON.parse(raw);
    if (!r || typeof r.at !== "number" || now - r.at > RESUME_MAX_AGE_MS || now < r.at) return null;
    return {
      conversation: typeof r.conversation === "string" ? r.conversation : null,
      draft: typeof r.draft === "string" ? r.draft : "",
      version: typeof r.version === "string" ? r.version : null,
    };
  } catch {
    return null;
  }
}
