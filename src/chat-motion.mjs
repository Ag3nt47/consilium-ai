export const SMOOTH_CHAT_FOLLOW_MS = 420;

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

/** Keep the latest row visible without coupling the DOM helper to React. */
/**
 * @param {{ scrollHeight: number, scrollTo(options: ScrollToOptions): void }} element
 * @param {ScrollBehavior} behavior
 */
export function scrollChatToEnd(element, behavior) {
  element.scrollTo({ top: element.scrollHeight, behavior });
}
