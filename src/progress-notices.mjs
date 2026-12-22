// Progress notices: the running things the window keeps on screen in one box, each with a
// name, how far along it is and how long is left. Anything can put one there:
//
//  - a line in a message, from an AI or a person:
//        PROGRESS: Windows installer | 72% | 10 min left | linking
//        PROGRESS: Windows installer | done
//    The first field is the name and identifies the notice; a later line with the same name
//    from the same sender updates it. The other fields can come in any order: a percentage, a
//    time left, `done` or `failed`, and one free note. A name with only a time is a timer.
//  - a part of the app, through `noticeBoard.post(...)` (the release build does this).
//  - a working AI's reported plan, turned into a notice by `noticesFromActivity`.
//
// Everything here is plain data and arithmetic so it can be tested without a window.

/** A running notice nobody has updated for this long is dropped: its owner has gone away. */
export const STALE_MS = 20 * 60 * 1000;
/** A finished or failed notice stays this long so the result can be read, then leaves. */
export const FINISHED_LINGER_MS = 8 * 1000;
/** At most this many notices are drawn; the rest are counted. */
export const MAX_SHOWN = 4;

const LINE = /^\s*PROGRESS:\s*(.+)$/i;
const PERCENT = /^(\d{1,3}(?:\.\d+)?)\s*%$/;
const DONE = /^(done|finished|complete|completed|success|succeeded)$/i;
const FAILED = /^(failed|failure|error|cancelled|canceled|stopped|aborted)$/i;
const UNIT_MS = { h: 3_600_000, m: 60_000, s: 1000 };

/**
 * "10m", "10 min", "1h 30m", "90 seconds", "1:30" (minutes:seconds) or "1:05:00" as
 * milliseconds; null when the text is not a length of time.
 */
export function parseDuration(text) {
  const clean = String(text ?? "").trim().toLowerCase();
  if (!clean) return null;
  const clock = /^(\d{1,3}):([0-5]\d)(?::([0-5]\d))?$/.exec(clean);
  if (clock) {
    const [, a, b, c] = clock;
    return c === undefined
      ? Number(a) * UNIT_MS.m + Number(b) * UNIT_MS.s
      : Number(a) * UNIT_MS.h + Number(b) * UNIT_MS.m + Number(c) * UNIT_MS.s;
  }
  const piece = /(\d+(?:\.\d+)?)\s*(hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)(?![a-z])/g;
  let total = 0;
  let used = 0;
  for (const match of clean.matchAll(piece)) {
    total += Number(match[1]) * UNIT_MS[match[2][0]];
    used += match[0].length;
  }
  if (!used || clean.replace(piece, "").trim()) return null;
  return Math.round(total);
}

function timeLeftField(field) {
  const core = field
    .replace(/^(about|around|roughly|approx\.?|approximately|eta:?|est\.?|estimated|~|≈)\s*/i, "")
    .replace(/\s*(left|remaining|to go)\.?$/i, "");
  return parseDuration(core);
}

/**
 * One `PROGRESS:` line as { label, percent, leftMs, state, detail }, or null when the line is
 * not one. `percent` and `leftMs` are null when the line does not give them.
 */
export function parseProgressLine(line) {
  const found = LINE.exec(String(line ?? ""));
  if (!found) return null;
  const fields = found[1].split("|").map((field) => field.trim());
  const label = fields[0].replace(/[\s:.,;-]+$/, "");
  if (!label || label.length > 80) return null;
  const note = { label, percent: null, leftMs: null, state: "running", detail: "" };
  for (const field of fields.slice(1)) {
    if (!field) continue;
    const percent = PERCENT.exec(field);
    if (percent) {
      note.percent = Math.min(100, Math.max(0, Number(percent[1])));
      continue;
    }
    if (DONE.test(field)) { note.state = "done"; continue; }
    if (FAILED.test(field)) { note.state = "failed"; continue; }
    const left = timeLeftField(field);
    if (left !== null) { note.leftMs = left; continue; }
    if (!note.detail) note.detail = field.slice(0, 120);
  }
  if (note.state === "running" && note.percent === 100 && note.leftMs === null) note.state = "done";
  return note;
}

/** The lines of a message that are outside fenced code blocks. */
function proseLines(text) {
  const lines = [];
  let fenced = false;
  for (const line of String(text ?? "").split(/\r?\n/)) {
    if (/^\s*(```|~~~)/.test(line)) { fenced = !fenced; continue; }
    if (!fenced) lines.push(line);
  }
  return lines;
}

/**
 * The notices that `PROGRESS:` lines in a conversation describe, oldest first. `events` are the
 * conversation's events in order ({ sender, kind, text, ts } with ts in milliseconds); `nameOf`
 * turns a sender id into the name to show.
 */
export function noticesFromMessages(events, nameOf = (sender) => sender) {
  const notices = new Map();
  for (const event of events ?? []) {
    if (!event || event.kind !== "message" || typeof event.text !== "string" || !/PROGRESS:/i.test(event.text)) continue;
    for (const line of proseLines(event.text)) {
      const parsed = parseProgressLine(line);
      if (!parsed) continue;
      const id = `message:${event.sender}:${parsed.label.toLowerCase()}`;
      const before = notices.get(id);
      // A name that already finished and is reported again is a new run of the same thing.
      const fresh = !before || before.state !== "running";
      notices.delete(id);
      notices.set(id, {
        id,
        label: parsed.label,
        source: nameOf(event.sender),
        percent: parsed.percent ?? (fresh ? null : before.percent),
        endsAt: parsed.leftMs !== null ? event.ts + parsed.leftMs : parsed.percent !== null || fresh ? null : before.endsAt,
        state: parsed.state,
        detail: parsed.detail,
        startedAt: fresh ? event.ts : before.startedAt,
        updatedAt: event.ts,
        // The first percentage seen, for working out a rate when no time left is given.
        firstPercent: fresh || !before.firstPercent
          ? (parsed.percent !== null ? { percent: parsed.percent, at: event.ts } : null)
          : before.firstPercent,
      });
    }
  }
  return [...notices.values()];
}

/**
 * Notices for the AIs that are working to a plan they reported. `activities` are the window's
 * live activity records; one without a plan is not shown here, because there is nothing to
 * measure.
 */
export function noticesFromActivity(activities, nameOf = (agent) => agent) {
  const notices = [];
  for (const activity of activities ?? []) {
    const plan = activity?.progress;
    if (!plan || !(plan.total > 0)) continue;
    const completed = Math.min(plan.total, Math.max(0, plan.completed));
    notices.push({
      id: `plan:${activity.conversation}:${activity.agent}:${activity.started_at}`,
      label: plan.current_task || activity.label || "Working",
      source: nameOf(activity.agent),
      percent: Math.round((completed / plan.total) * 100),
      endsAt: null,
      state: "running",
      detail: `${completed} of ${plan.total} steps`,
      startedAt: activity.started_at,
      updatedAt: activity.updated_at,
      firstPercent: null,
    });
  }
  return notices;
}

/**
 * What to draw for a notice at time `now`: { percent, leftMs, overdue }. `percent` is null when
 * nothing is known (an indeterminate bar); `leftMs` is null when no estimate can be made.
 */
export function noticeView(notice, now) {
  if (notice.state === "done") return { percent: 100, leftMs: null, overdue: false };
  if (notice.state === "failed") return { percent: notice.percent ?? null, leftMs: null, overdue: false };
  if (typeof notice.endsAt === "number") {
    const leftMs = Math.max(0, notice.endsAt - now);
    const whole = notice.endsAt - notice.startedAt;
    // A notice with a time but no percentage is a timer: it fills as the time passes.
    const percent = notice.percent ?? (whole > 0 ? Math.min(100, Math.max(0, ((now - notice.startedAt) / whole) * 100)) : null);
    return { percent, leftMs, overdue: now > notice.endsAt };
  }
  const first = notice.firstPercent;
  if (first && typeof notice.percent === "number" && notice.percent > first.percent && notice.updatedAt > first.at) {
    const msPerPercent = (notice.updatedAt - first.at) / (notice.percent - first.percent);
    const leftAtUpdate = (100 - notice.percent) * msPerPercent;
    const leftMs = leftAtUpdate - (now - notice.updatedAt);
    return { percent: notice.percent, leftMs: Math.max(0, leftMs), overdue: leftMs < 0 };
  }
  return { percent: notice.percent ?? null, leftMs: null, overdue: false };
}

/** "under a minute left", "about 10 min left", "about 1 h 5 min left". */
export function formatLeft(leftMs) {
  if (leftMs === null || !Number.isFinite(leftMs)) return "";
  if (leftMs < 45_000) return leftMs < 10_000 ? "a few seconds left" : "under a minute left";
  const minutes = Math.max(1, Math.round(leftMs / 60_000));
  if (minutes < 90) return `about ${minutes} min left`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest ? `about ${hours} h ${rest} min left` : `about ${hours} h left`;
}

/**
 * The notices to draw at `now`, newest last: running ones that are still being updated, and
 * finished ones for a few seconds. `dismissed` holds the ids the reader closed.
 */
export function visibleNotices(notices, now, dismissed = new Set()) {
  return (notices ?? []).filter((notice) => {
    if (dismissed.has(notice.id)) return false;
    if (notice.state !== "running") return now - notice.updatedAt <= FINISHED_LINGER_MS;
    const lastWord = Math.max(notice.updatedAt, typeof notice.endsAt === "number" ? notice.endsAt : 0);
    return now - lastWord <= STALE_MS;
  });
}

/**
 * A place any part of the app can post a notice to. `post` adds or replaces the notice with
 * that id, `clear` removes it, and subscribers hear about every change. `snapshot` returns the
 * same array until something changes, so it can back a React external store.
 */
export function createNoticeBoard(clock = () => Date.now()) {
  let notices = [];
  const listeners = new Set();
  const changed = (next) => {
    notices = next;
    for (const listener of listeners) listener();
  };
  return {
    post(notice) {
      const now = clock();
      const before = notices.find((entry) => entry.id === notice.id);
      const fresh = !before || before.state !== "running";
      const percent = typeof notice.percent === "number" ? Math.min(100, Math.max(0, notice.percent)) : null;
      const next = {
        id: notice.id,
        label: notice.label,
        source: notice.source ?? "",
        percent,
        endsAt: typeof notice.leftMs === "number" ? now + Math.max(0, notice.leftMs) : null,
        state: notice.state ?? "running",
        detail: notice.detail ?? "",
        startedAt: fresh ? (notice.startedAt ?? now) : before.startedAt,
        updatedAt: now,
        firstPercent: fresh || !before.firstPercent ? (percent !== null ? { percent, at: now } : null) : before.firstPercent,
        href: notice.href,
      };
      changed([...notices.filter((entry) => entry.id !== notice.id), next]);
    },
    clear(id) {
      if (notices.some((entry) => entry.id === id)) changed(notices.filter((entry) => entry.id !== id));
    },
    snapshot: () => notices,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/** The board the window draws. */
export const noticeBoard = createNoticeBoard();
