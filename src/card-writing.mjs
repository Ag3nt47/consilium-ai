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

/**
 * Advance a live target without replaying characters already painted. `steps` is how many
 * frames of the cadence this one stands for: more than one when the writer was kept waiting.
 */
export function nextCardWritingFrame(shown, text, steps = 1) {
  const prefix = commonWritingPrefix(shown, text);
  const characters = Array.from(text);
  const step = Math.max(1, Math.ceil(characters.length / 18));
  return characters.slice(0, Array.from(prefix).length + step * Math.max(1, Math.floor(steps))).join("");
}

/**
 * How many frames of a cadence are owed at `now` when the next one was due at `dueAt`.
 *
 * A timer on a busy window fires late. Counting the frames it missed keeps the writing on the
 * clock: it finishes when it was meant to instead of taking one late timer for every frame.
 */
export function writingStepsDue(dueAt, now, stepMs = CARD_WRITING_STEP_MS) {
  return 1 + Math.max(0, Math.floor((now - dueAt) / stepMs));
}

/**
 * One timer callback of the card writer: what to show now and when its next frame is due.
 *
 * A timer that ran in time keeps the pace the writing always had, one frame 31 ms after the
 * last. Only a timer a whole frame late or more goes by the clock and writes what it missed.
 */
export function advanceCardWriting(shown, text, dueAt, now) {
  const steps = writingStepsDue(dueAt, now);
  return {
    shown: nextCardWritingFrame(shown, text, steps),
    dueAt: steps === 1 ? now + CARD_WRITING_STEP_MS : dueAt + steps * CARD_WRITING_STEP_MS,
  };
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
