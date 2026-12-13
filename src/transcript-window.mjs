// Which part of a conversation the chat draws.
//
// A council that runs for days files thousands of messages into one conversation. Drawing all of
// them on every launch made the window use gigabytes of memory and stop responding, and no
// restart could help because the whole conversation was drawn again. The chat therefore draws
// only a window at the end of the conversation; the earlier part stays on disk and in memory and
// is one click away.
//
// The window is a start index into the conversation's events, which only ever grow at the end.

/** Events drawn when a conversation opens, and kept while the reader follows the newest. */
export const TRANSCRIPT_WINDOW = 120;
/** Further events drawn by each "Show earlier messages". */
export const TRANSCRIPT_STEP = 120;
/** How far the drawn part may outgrow the window before its oldest events are dropped again. */
export const TRANSCRIPT_SLACK = 120;

/** Where drawing starts when a conversation of `length` events opens. */
export function initialStart(length, size = TRANSCRIPT_WINDOW) {
  return Math.max(0, length - size);
}

/**
 * Where drawing starts after the conversation grew to `length` events.
 *
 * While the reader follows the newest message, the oldest drawn events are dropped once the drawn
 * part passes the window plus its slack, so a chat left open for days stays the same size. A
 * reader who scrolled up keeps everything drawn: removing messages above the view would move the
 * text they are reading.
 */
export function advanceStart(start, length, following, size = TRANSCRIPT_WINDOW, slack = TRANSCRIPT_SLACK) {
  if (start > length) return initialStart(length, size);
  if (!following) return start;
  return length - start > size + slack ? length - size : start;
}

/** Where drawing starts after "Show earlier messages". */
export function earlierStart(start, step = TRANSCRIPT_STEP) {
  return Math.max(0, start - step);
}

/** Where drawing must start for the event at `index` to be drawn, with a few before it for context. */
export function startForIndex(start, index, lead = 8) {
  if (index < 0 || index >= start) return start;
  return Math.max(0, index - lead);
}
