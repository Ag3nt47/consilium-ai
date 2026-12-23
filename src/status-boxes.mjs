// Status boxes an AI (or a person) draws in the chat. One closed fence holding one JSON object:
//
//     ```status
//     {"id":"installer","title":"Windows installer","blocks":[
//       {"type":"bar","label":"Compile","percent":72,"note":"linking"},
//       {"type":"timer","label":"Time left","left":"10 min"},
//       {"type":"steps","items":[{"text":"Build","state":"done"},{"text":"Sign","state":"doing"}]},
//       {"type":"stats","items":[{"label":"Tests","value":"1,576"}]},
//       {"type":"spark","label":"Memory","values":[41,44,52,61]},
//       {"type":"buttons","items":[{"label":"Stop it","say":"Stop the installer build"}]}]}
//     ```
//
// The writer chooses the layout from those blocks; Consilium draws them in the theme, so nothing
// the writer sends is run or loaded. A later fence with the same id from the same sender replaces
// the box, `"state":"done"` or `"failed"` finishes it and `"close":true` takes it away. A box is
// live in the dock above the chat while it runs, and stays in its message as a record.
import { parseDuration } from "./progress-lines.mjs";

export const STATUS_LANGUAGES = new Set(["status", "statusbox", "status-box"]);
/** A fence larger than this is not a status box. */
export const MAX_STATUS_BYTES = 8 * 1024;
export const MAX_BLOCKS = 8;
/** The dock holds this many AI boxes; older ones stay in their messages. */
export const MAX_LIVE_BOXES = 3;
/** A running box nobody has updated for this long has been forgotten by its writer. */
export const QUIET_MS = 20 * 60 * 1000;
/** How long a finished box stays in the dock. */
export const DONE_MS = 20_000;
export const FAILED_MS = 2 * 60 * 1000;
/** Only the newest messages can hold a box that is still live. */
const NEWEST_EVENTS = 300;

const STATES = new Set(["running", "done", "failed"]);
const STEP_STATES = new Set(["done", "doing", "todo", "failed"]);

export function isStatusLanguage(language) {
  return STATUS_LANGUAGES.has(String(language ?? "").toLowerCase());
}

const text = (value, limit) => (typeof value === "string" || typeof value === "number" ? String(value).replace(/\s+/g, " ").trim().slice(0, limit) : "");
const list = (value, limit) => (Array.isArray(value) ? value.slice(0, limit) : []);

function percentOf(value) {
  const number = typeof value === "string" ? Number(value.replace(/%$/, "")) : value;
  return typeof number === "number" && Number.isFinite(number) ? Math.min(100, Math.max(0, number)) : null;
}

/** When a timer ends or began, in ms: an ISO time, or a duration counted from the message. */
function moment(value, at, sign) {
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) return at + sign * value * 1000;
  if (typeof value !== "string") return null;
  const duration = parseDuration(value.replace(/\s*(?:left|remaining|ago)\.?$/i, ""));
  if (duration !== null) return at + sign * duration;
  const parsed = /^\d{4}-\d\d-\d\dT/.test(value) ? Date.parse(value) : NaN;
  return Number.isFinite(parsed) ? parsed : null;
}

function block(raw, at) {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const label = text(raw.label, 60);
  switch (raw.type) {
    case "text": {
      const body = text(raw.text, 240);
      return body ? { type: "text", text: body } : null;
    }
    case "bar":
      return { type: "bar", label, percent: percentOf(raw.percent), note: text(raw.note, 60) };
    case "timer": {
      const endsAt = moment(raw.until ?? raw.left, at, 1);
      const startedAt = endsAt === null ? moment(raw.since ?? raw.elapsed, at, -1) ?? at : null;
      return { type: "timer", label, endsAt, startedAt };
    }
    case "steps": {
      const items = list(raw.items, 8)
        .map((item) => (typeof item === "string" ? { text: text(item, 80), state: "todo" } : { text: text(item?.text, 80), state: STEP_STATES.has(item?.state) ? item.state : "todo" }))
        .filter((item) => item.text);
      return items.length ? { type: "steps", items } : null;
    }
    case "stats": {
      const items = list(raw.items, 6).map((item) => ({ label: text(item?.label, 24), value: text(item?.value, 24) })).filter((item) => item.label && item.value);
      return items.length ? { type: "stats", items } : null;
    }
    case "spark": {
      const values = list(raw.values, 60).filter((value) => typeof value === "number" && Number.isFinite(value));
      return values.length >= 2 ? { type: "spark", label, values } : null;
    }
    case "buttons": {
      const items = list(raw.items, 4).map((item) => ({ label: text(item?.label, 28), say: text(item?.say, 200) })).filter((item) => item.label && item.say);
      return items.length ? { type: "buttons", items } : null;
    }
    default:
      return null;
  }
}

/**
 * The fence's JSON as a box, or why it is not one. `at` is when its message was sent: durations
 * ("10 min left") count from then, so a box read back later still ends at the same moment.
 */
export function parseStatusBox(source, at = 0) {
  const raw = String(source ?? "");
  if (new TextEncoder().encode(raw).byteLength > MAX_STATUS_BYTES) return { ok: false, error: "The status box is larger than 8 KB." };
  let value;
  try { value = JSON.parse(raw); } catch { return { ok: false, error: "The status box is not valid JSON." }; }
  if (!value || typeof value !== "object" || Array.isArray(value)) return { ok: false, error: "The status box must be one JSON object." };
  const title = text(value.title, 80);
  const id = text(value.id, 40).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40);
  if (!id) return { ok: false, error: "The status box needs a title or an id." };
  const blocks = list(value.blocks, MAX_BLOCKS).map((raw) => block(raw, at)).filter(Boolean);
  const close = value.close === true;
  if (!blocks.length && !close && !title) return { ok: false, error: "The status box has nothing to show." };
  return { ok: true, box: { id, title: title || id, state: STATES.has(value.state) ? value.state : "running", close, blocks } };
}

function closedFences(body) {
  const found = [];
  let open = null;
  for (const line of String(body ?? "").split("\n")) {
    const mark = /^\s*```\s*([\w-]*)\s*$/.exec(line.replace(/\r$/, ""));
    if (!open) {
      if (mark) open = { lang: mark[1], lines: [] };
    } else if (mark && !mark[1]) {
      found.push({ lang: open.lang, code: open.lines.join("\n") });
      open = null;
    } else {
      open.lines.push(line);
    }
  }
  return found;
}

/**
 * The boxes still live at `now`, oldest first: the newest fence for each sender and id, unless it
 * was closed, finished too long ago or has gone quiet.
 */
export function liveStatusBoxes(events, now, nameOf = (sender) => sender) {
  const latest = new Map();
  for (const event of events.slice(-NEWEST_EVENTS)) {
    if (event.kind !== "message" || !event.text.includes("```")) continue;
    for (const fence of closedFences(event.text)) {
      if (!isStatusLanguage(fence.lang)) continue;
      const parsed = parseStatusBox(fence.code, event.ts);
      if (!parsed.ok) continue;
      const key = `${event.sender}:${parsed.box.id}`;
      latest.delete(key);
      latest.set(key, { key, sender: event.sender, by: nameOf(event.sender), at: event.ts, box: parsed.box });
    }
  }
  const live = [...latest.values()].filter(({ at, box }) => {
    if (box.close) return false;
    const age = now - at;
    return box.state === "running" ? age < QUIET_MS : age < (box.state === "failed" ? FAILED_MS : DONE_MS);
  });
  return live.slice(-MAX_LIVE_BOXES);
}

/** "12 min left", "45 s left", "1 h 5 min" for a timer block at `now`. */
export function timerText(timer, now) {
  const ms = timer.endsAt !== null ? timer.endsAt - now : now - (timer.startedAt ?? now);
  if (timer.endsAt !== null && ms <= 0) return "Time is up";
  const seconds = Math.max(0, Math.round(ms / 1000));
  const amount = seconds < 60 ? `${seconds} s`
    : seconds < 3600 ? `${Math.floor(seconds / 60)} min${seconds < 600 && seconds % 60 ? ` ${seconds % 60} s` : ""}`
    : `${Math.floor(seconds / 3600)} h ${Math.floor((seconds % 3600) / 60)} min`;
  return timer.endsAt !== null ? `${amount} left` : amount;
}

/** A sparkline as SVG path data in a `width` by `height` box, lowest value on the bottom edge. */
export function sparkPath(values, width, height) {
  const low = Math.min(...values);
  const span = Math.max(...values) - low || 1;
  const step = width / (values.length - 1);
  return values.map((value, index) => `${index ? "L" : "M"}${(index * step).toFixed(1)} ${(height - ((value - low) / span) * height).toFixed(1)}`).join(" ");
}

/** The box's one-line summary: its first bar's percentage, else its first timer, else its state. */
export function briefText(box, now) {
  if (box.state === "done") return "Done";
  if (box.state === "failed") return "Failed";
  for (const item of box.blocks) {
    if (item.type === "bar" && item.percent !== null) return `${Math.floor(item.percent)}%`;
    if (item.type === "timer") return timerText(item, now);
  }
  return "Running";
}
