export const CARD_WRITING_STEP_MS = 31;
export const HINT_WRITING_DELAY_MS = 90;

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
