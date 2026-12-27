// Progress an AI or a person reports in the chat, for the live progress box. One line of its own:
//
//     PROGRESS: Windows installer | 72% | 10 min left | linking
//     PROGRESS: Windows installer | done
//
// The first field names the item; a later line with that name from the same sender updates it. The
// others come in any order: a percentage, a time left, `done` or `failed`, and one note. A name
// with only a time is a timer. Lines inside fenced code are examples, not reports.

/** A running item nobody has updated for this long after its last word is dropped. */
export const QUIET_MS = 20 * 60 * 1000;
/** Only the newest messages can hold something that is still running. */
const NEWEST_EVENTS = 300;
/** One chat cannot fill the box. */
const MAX_ITEMS = 6;

const LINE = /^\s*PROGRESS:\s*(\S.*)$/i;
const PERCENT = /^(\d{1,3}(?:\.\d+)?)\s*%$/;
const DONE = /^(?:done|finished|completed?|success|succeeded)$/i;
const FAILED = /^(?:failed|failure|error|cancelled|canceled|stopped|aborted)$/i;
const UNIT_MS = { h: 3_600_000, m: 60_000, s: 1_000 };

/** "10m", "10 min", "1h 30m", "90 seconds", "1:30" (minutes) or "1:05:00" in ms, else null. */
export function parseDuration(text) {
  const clean = String(text ?? "").trim().toLowerCase();
  const clock = /^(\d{1,3}):([0-5]\d)(?::([0-5]\d))?$/.exec(clean);
  if (clock) {
    const [a, b, c] = clock.slice(1).map(Number);
    return clock[3] === undefined ? a * UNIT_MS.m + b * UNIT_MS.s : a * UNIT_MS.h + b * UNIT_MS.m + c * UNIT_MS.s;
  }
  const piece = /(\d+(?:\.\d+)?)\s*(hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)(?![a-z])/g;
  let total = 0;
  for (const match of clean.matchAll(piece)) total += Number(match[1]) * UNIT_MS[match[2][0]];
  return total > 0 && !clean.replace(piece, "").trim() ? Math.round(total) : null;
}

const timeLeft = (field) => parseDuration(field
  .replace(/^(?:about|around|roughly|approx\.?|eta:?|~|≈)\s*/i, "")
  .replace(/\s*(?:left|remaining|to go)\.?$/i, ""));

/** One line as { title, percent, leftMs, state, detail }, or null when it is not a report. */
export function parseProgressLine(line) {
  const found = LINE.exec(line);
  if (!found) return null;
  const [name, ...fields] = found[1].split("|").map((field) => field.trim());
  if (!name || name.length > 80 || /^<.*>$/.test(name)) return null;
  const report = { title: name, percent: null, leftMs: null, state: "running", detail: "" };
  for (const field of fields) {
    const percent = PERCENT.exec(field);
    const left = timeLeft(field);
    if (percent) report.percent = Math.min(100, Number(percent[1]));
    else if (DONE.test(field)) report.state = "success";
    else if (FAILED.test(field)) report.state = "failed";
    else if (left !== null) report.leftMs = left;
    else if (field && !report.detail) report.detail = field.slice(0, 120);
  }
  if (report.state === "running" && report.percent === 100 && report.leftMs === null) report.state = "success";
  return report;
}

function proseLines(text) {
  const lines = [];
  let fence = null;
  for (const line of text.split(/\r?\n/)) {
    const mark = /^\s*(`{3,}|~{3,})/.exec(line)?.[1];
    if (mark && !fence) fence = mark;
    else if (mark && mark[0] === fence[0] && mark.length >= fence.length) fence = null;
    else if (!fence) lines.push(line);
  }
  return lines;
}

/**
 * What the newest reports in a chat's events say, oldest first: items for the live progress store,
 * each with its `state`, `updatedAt` and `seenAt` (the time after which it counts as quiet).
 */
export function progressFromMessages(events, nameOf = (sender) => sender) {
  const reports = new Map();
  for (const event of events.slice(-NEWEST_EVENTS)) {
    if (event.kind !== "message" || !/PROGRESS:/i.test(event.text)) continue;
    for (const line of proseLines(event.text)) {
      const report = parseProgressLine(line);
      if (!report) continue;
      const id = `message:${event.sender}:${report.title.toLowerCase()}`;
      const known = reports.get(id);
      const before = known?.state === "running" ? known : null;
      const percent = report.percent ?? before?.percent ?? null;
      const first = before?.first ?? (report.percent === null ? null : { percent, at: event.ts });
      let endsAt = report.leftMs !== null ? event.ts + report.leftMs : report.percent === null ? before?.endsAt : undefined;
      // Without a stated time, the pace between two reported percentages gives one.
      if (endsAt === undefined && first && percent > first.percent && event.ts > first.at) {
        endsAt = event.ts + ((100 - percent) * (event.ts - first.at)) / (percent - first.percent);
      }
      reports.delete(id);
      reports.set(id, {
        id, title: report.title, percent, endsAt, first, state: report.state, updatedAt: event.ts,
        detail: [nameOf(event.sender), report.detail].filter(Boolean).join(": "),
        startedAt: before?.startedAt ?? event.ts,
        seenAt: Math.max(event.ts, endsAt ?? 0),
      });
    }
  }
  return [...reports.values()].slice(-MAX_ITEMS);
}

/**
 * Keeps a live progress store in step with one chat's reports. Call it with every change of the
 * events; `stop` takes the chat's items out again.
 */
export function followMessages(store, { now = () => Date.now() } = {}) {
  const posted = new Map();
  return {
    update(events, nameOf) {
      const at = now();
      const reports = progressFromMessages(events, nameOf);
      const present = new Set(reports.map((report) => report.id));
      for (const id of posted.keys()) {
        if (present.has(id)) continue;
        posted.delete(id); // its message was deleted, or newer reports took its place
        store.remove(id);
      }
      for (const { state, updatedAt, seenAt, first: _first, ...item } of reports) {
        const version = `${updatedAt}|${state}|${item.percent}|${item.endsAt}|${item.detail}`;
        if (posted.get(item.id) === version) continue;
        // An old chat's reports are history: only what is still current is shown.
        if (state === "running" ? at - seenAt > QUIET_MS : !posted.has(item.id)) continue;
        posted.set(item.id, version);
        // A lone percentage has no pace yet, so no time may be projected from the first report.
        const paced = item.percent === null || item.endsAt !== undefined;
        if (state === "running") store.post({ ...item, startedAt: paced ? item.startedAt : null, staleAfterMs: Math.max(0, seenAt - at) + QUIET_MS });
        else store.finish(item.id, state, { detail: item.detail, elapsedMs: updatedAt - item.startedAt });
      }
    },
    stop() {
      for (const id of posted.keys()) store.remove(id);
      posted.clear();
    },
  };
}
