export const SMOOTH_CHAT_FOLLOW_MS = 420;

/** Advance a following transcript toward its live end without skipping the motion after a stall. */
export function chatGlideStep(top, end, frameMs) {
  const gap = end - top;
  if (Math.abs(gap) <= 4) return end;
  const elapsed = Math.max(1, Math.min(48, frameMs));
  const fraction = 1 - Math.exp(-elapsed / (SMOOTH_CHAT_FOLLOW_MS / 5));
  return top + Math.sign(gap) * Math.max(1, Math.abs(gap) * fraction);
}

/** Chat motion follows both the in-app effects switch and the OS accessibility setting. */
/**
 * @param {boolean} effects
 * @param {string} adaptiveMode
 * @param {boolean} reducedMotion
 */
export function chatMotionEnabled(effects, adaptiveMode, reducedMotion) {
  return Boolean(effects) && adaptiveMode !== "eco" && !reducedMotion;
}

/** @param {boolean} enabled */
export function chatScrollBehavior(enabled) {
  return enabled ? "smooth" : "auto";
}

/** The same bottom threshold is used by follow mode and the next card's entrance. */
export function chatAtEnd(element) {
  return element.scrollHeight - element.scrollTop - element.clientHeight <= 4;
}

/**
 * Whether the jump-to-latest button belongs on screen: the view is off the newest message and
 * the chat is not already on its way there.
 * @param {boolean} atEnd
 * @param {boolean} following
 */
export function jumpToLatestShown(atEnd, following) {
  return !atEnd && !following;
}

/** Keep the latest row visible without coupling the DOM helper to React. */
/**
 * @param {{ scrollHeight: number, scrollTo(options: ScrollToOptions): void }} element
 * @param {ScrollBehavior} behavior
 */
export function scrollChatToEnd(element, behavior) {
  element.scrollTo({ top: element.scrollHeight, behavior });
}
