// Applies a staged screen-only update by itself, at a moment that can't interrupt the human.
// The open conversation and the unsent draft are carried across the reload in sessionStorage.
// Order matters: save the resume point, swap the screen, reload; the new screen reads it and
// only removes it once the swap is confirmed, so a rollback still restores the draft.

/** How long the human must leave keyboard and mouse alone before the screen reloads. */
export const IDLE_MS = 4000;
/** A saved resume point older than this belongs to some earlier reload and is ignored. */
export const RESUME_MAX_AGE_MS = 120_000;
export const RESUME_KEY = "consilium.ui-resume.v1";

/**
 * Whether now is a safe moment: automatic apply is on, a screen update is staged, no update is
 * already running, no dialog is open, the human isn't typing in a field whose text a reload
 * would lose (the main draft is saved, so it doesn't count), they aren't scrolled up reading
 * earlier messages, nothing in the composer would be lost (unsent attachments, a recording or
 * transcription in progress), and they've been idle long enough.
 */
export function readyToApply({ enabled, staged, updating, dialogOpen, editingOther, reading, attachments, capturing, idleMs }) {
  return Boolean(
    enabled && staged && !updating && !dialogOpen && !editingOther && !reading &&
      !(attachments > 0) && !capturing && idleMs >= IDLE_MS,
  );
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

/** Removes the resume point. Called once the new screen has confirmed it started, or when the
 * swap it was saved for failed. */
export function clearResume(storage) {
  try {
    storage.removeItem(RESUME_KEY);
  } catch {
    /* nothing more to do */
  }
}

/**
 * Reads the resume point without removing it, so a screen that starts and is then rolled back
 * still finds it on the previous screen. Null when there is none or it is stale or malformed.
 */
export function peekResume(storage, now = Date.now()) {
  let raw = null;
  try {
    raw = storage.getItem(RESUME_KEY);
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

/**
 * Whether to go ahead with a reload after trying to save the resume point. An automatic apply
 * never reloads over an unsent draft it couldn't save; a manual one asks first.
 */
export function mayReload({ saved, draft, automatic }) {
  if (saved || !draft.trim()) return "yes";
  return automatic ? "no" : "ask";
}
