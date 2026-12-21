export const CARD_WRITING_STEP_MS = 31;
export const HINT_WRITING_DELAY_MS = 90;
export const NETRUNNER_LINE_MS = 420;
export const NETRUNNER_BOX_MS = 380;
export const NETRUNNER_CONTENT_START_MS = NETRUNNER_LINE_MS + NETRUNNER_BOX_MS;
export const NETRUNNER_REVEAL_ACTIVE_MS = 2400;

export function netrunnerNestedWritingDelay(order) {
  return 2 * NETRUNNER_CONTENT_START_MS + Math.min(order, 5) * 24;
}

/** Keep the visible prefix when a provider appends to or corrects a partial message. */
export function commonWritingPrefix(shown, text) {
  const previous = Array.from(shown);
  const target = Array.from(text);
  let common = 0;
  while (common < previous.length && previous[common] === target[common]) common++;
  return previous.slice(0, common).join("");
}

/** Advance a live target without replaying characters already painted. */
export function nextCardWritingFrame(shown, text) {
  const prefix = commonWritingPrefix(shown, text);
  const characters = Array.from(text);
  const step = Math.max(1, Math.ceil(characters.length / 18));
  return characters.slice(0, Array.from(prefix).length + step).join("");
}

/** At most 18 cumulative frames, keeping Unicode code points and whitespace intact. */
export function cardWritingFrames(text) {
  const characters = Array.from(text);
  const step = Math.max(1, Math.ceil(characters.length / 18));
  const frames = [];
  let shown = "";
  for (let offset = 0; offset < characters.length; offset += step) {
    shown += characters.slice(offset, offset + step).join("");
    frames.push(shown);
  }
  return frames;
}
