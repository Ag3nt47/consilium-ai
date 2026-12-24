// Generative UI widgets: interactive cards an AI draws in the chat from data, not markup.
//
//     ```widget
//     {"widget_id":"deploy-gate","type":"approval","version":1,"title":"Deploy to staging",
//      "lifecycle_state":"ready","source_run_id":"task-5034",
//      "data":{"action":"Push build 0.3.91 to the staging server","risk":"medium"}}
//     ```
//
// Three tiers, tried in this order:
//   1. a widget fence like the one above, checked against its type here and drawn by Consilium
//      in the theme (WidgetCard.tsx). Nothing the writer sends is run or loaded;
//   2. a `material` fence (materials.mjs) or a window in the workspace, for a visual no widget
//      type can express. Those run in a sandbox with no network;
//   3. plain text, when a widget fence does not pass its checks. `widgetFallback` builds it, so
//      a bad payload never breaks the chat.
//
// A widget never changes anything by itself. A click becomes a typed action event that names the
// widget and its version (`actionEvent`), the router refuses it when a newer version of that
// widget exists or the same action was already sent (`createActionRouter`), and what is delivered
// is one `WIDGET-ACTION:` line to the AI that drew the widget (`actionLine`). An AI updates a
// widget by posting the same `widget_id` again with a higher `version`.

export const WIDGET_LANGUAGES = new Set(["widget", "genui"]);
export const MAX_WIDGET_BYTES = 128 * 1024;
export const LIFECYCLE_STATES = ["loading", "partial", "ready", "stale", "error"];
/** `app` follows Consilium's theme; `light` and `dark` are fixed palettes for a preview or export. */
export const THEME_OVERRIDES = ["app", "light", "dark"];
export const ACTION_PREFIX = "WIDGET-ACTION:";
/** Only the newest messages are searched for widgets and for the actions taken on them. */
const NEWEST_EVENTS = 400;

export function isWidgetLanguage(language) {
  return WIDGET_LANGUAGES.has(String(language ?? "").toLowerCase());
}

const isObject = (value) => Boolean(value) && typeof value === "object" && !Array.isArray(value);
const line = (value, limit) => (typeof value === "string" || typeof value === "number"
  ? String(value).replace(/[\u0000-\u001f\u007f]/g, " ").replace(/\s+/g, " ").trim().slice(0, limit) : "");
const block = (value, limit) => (typeof value === "string" ? value.replace(/\r\n?/g, "\n").replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, "").slice(0, limit) : "");
const number = (value) => (typeof value === "number" && Number.isFinite(value) ? value : null);
const bad = (error) => ({ ok: false, error });
const ID = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$/;

// ---------------------------------------------------------------------------------------------
// Widget types. Each one checks and tidies its own `data`, lists the actions it may send, and
// can say itself in plain text.

const CHART_KINDS = ["line", "area", "bar", "scatter"];
const MAX_SERIES = 8;
const MAX_POINTS = 500;

function chart(data) {
  const kind = CHART_KINDS.includes(data.kind) ? data.kind : null;
  if (!kind) return bad(`A chart's kind must be one of ${CHART_KINDS.join(", ")}.`);
  if (!Array.isArray(data.series) || !data.series.length) return bad("A chart needs at least one series.");
  if (data.series.length > MAX_SERIES) return bad(`A chart holds at most ${MAX_SERIES} series.`);
  const categories = Array.isArray(data.categories) ? data.categories.slice(0, MAX_POINTS).map((label) => line(label, 40)) : null;
  if (categories && !categories.length) return bad("A chart's categories must not be empty.");
  if (kind === "bar" && !categories) return bad("A bar chart needs categories.");
  const series = [];
  for (const raw of data.series) {
    if (!isObject(raw)) return bad("Each chart series must be an object.");
    const name = line(raw.name, 40) || `Series ${series.length + 1}`;
    let points;
    if (categories) {
      if (!Array.isArray(raw.values) || raw.values.length !== categories.length) return bad(`Series "${name}" needs one value for each category.`);
      points = raw.values.map((value, index) => ({ x: index, y: number(value) }));
    } else {
      if (!Array.isArray(raw.points) || !raw.points.length) return bad(`Series "${name}" needs points, each [x, y].`);
      if (raw.points.length > MAX_POINTS) return bad(`Series "${name}" has more than ${MAX_POINTS} points.`);
      points = raw.points.map((point) => (Array.isArray(point) ? { x: number(point[0]), y: number(point[1]) } : { x: null, y: null }));
      if (points.some((point) => point.x === null)) return bad(`Series "${name}" has a point without a numeric x.`);
    }
    // A missing y is a gap in a category chart; anywhere else it is a mistake.
    if (points.some((point) => point.y === null) && !(categories && raw.values.every((value) => value === null || number(value) !== null))) {
      return bad(`Series "${name}" has a value that is not a number.`);
    }
    if (!points.some((point) => point.y !== null)) return bad(`Series "${name}" has no values.`);
    series.push({ name, points });
  }
  return { ok: true, data: { kind, categories, series, xLabel: line(data.x_label, 60), yLabel: line(data.y_label, 60), unit: line(data.unit, 12) } };
}

function chartText(data) {
  const out = [];
  for (const series of data.series) {
    const values = series.points.filter((point) => point.y !== null).map((point) => `${data.categories ? data.categories[point.x] : point.x}: ${point.y}${data.unit}`);
    out.push(`${series.name}: ${values.slice(0, 12).join(", ")}${values.length > 12 ? `, … (${values.length} points)` : ""}`);
  }
  return out;
}

/** The chart's numbers as CSV: one row per x, one column per series. */
export function chartCsv(data) {
  const cell = (value) => (/[",\n]/.test(String(value)) ? `"${String(value).replaceAll('"', '""')}"` : String(value));
  const xs = data.categories ? data.categories.map((_, index) => index) : [...new Set(data.series.flatMap((series) => series.points.map((point) => point.x)))].sort((a, b) => a - b);
  const rows = [[data.xLabel || "x", ...data.series.map((series) => series.name)]];
  for (const x of xs) {
    rows.push([data.categories ? data.categories[x] : x, ...data.series.map((series) => series.points.find((point) => point.x === x)?.y ?? "")]);
  }
  return rows.map((row) => row.map(cell).join(",")).join("\n") + "\n";
}

const MAX_CHANGES = 40;
const MAX_CHANGE_CHARS = 8000;

function diff(data) {
  if (!Array.isArray(data.changes) || !data.changes.length) return bad("A diff needs at least one change.");
  if (data.changes.length > MAX_CHANGES) return bad(`A diff holds at most ${MAX_CHANGES} changes.`);
  const seen = new Set();
  const changes = [];
  for (const raw of data.changes) {
    if (!isObject(raw)) return bad("Each change must be an object.");
    const id = line(raw.id, 64);
    if (!ID.test(id) || seen.has(id)) return bad("Each change needs its own short id.");
    seen.add(id);
    const before = block(raw.before, MAX_CHANGE_CHARS);
    const after = block(raw.after, MAX_CHANGE_CHARS);
    if (!before && !after) return bad(`Change "${id}" has neither a before nor an after.`);
    changes.push({ id, heading: line(raw.heading, 120), before, after, note: line(raw.note, 240) });
  }
  return { ok: true, data: { subject: line(data.subject, 160), changes } };
}

const diffText = (data) => data.changes.flatMap((change) => [
  `${change.heading || change.id}${change.note ? ` (${change.note})` : ""}`,
  ...change.before.split("\n").filter(Boolean).map((text) => `- ${text}`),
  ...change.after.split("\n").filter(Boolean).map((text) => `+ ${text}`),
]);

const RISKS = ["low", "medium", "high"];

function approval(data) {
  const action = line(data.action, 300);
  if (!action) return bad("An approval card must say what will happen, in `action`.");
  const risk = RISKS.includes(data.risk) ? data.risk : null;
  if (!risk) return bad(`An approval card's risk must be one of ${RISKS.join(", ")}.`);
  return {
    ok: true,
    data: {
      action,
      risk,
      command: block(data.command, 4000),
      details: (Array.isArray(data.details) ? data.details : []).slice(0, 8).map((text) => line(text, 240)).filter(Boolean),
      blastRadius: line(data.blast_radius, 400),
      rollback: line(data.rollback, 400),
    },
  };
}

const approvalText = (data) => [
  `Asks to: ${data.action}`,
  `Risk: ${data.risk}`,
  ...(data.command ? [`Command: ${data.command}`] : []),
  ...data.details,
  ...(data.blastRadius ? [`Affects: ${data.blastRadius}`] : []),
  ...(data.rollback ? [`To undo: ${data.rollback}`] : []),
];

const NODE_STATES = ["queued", "running", "paused", "blocked", "failed", "done"];
const MAX_NODES = 200;

function tree(data) {
  if (!Array.isArray(data.nodes) || !data.nodes.length) return bad("A tree needs at least one node.");
  if (data.nodes.length > MAX_NODES) return bad(`A tree holds at most ${MAX_NODES} nodes.`);
  const nodes = new Map();
  for (const raw of data.nodes) {
    if (!isObject(raw)) return bad("Each tree node must be an object.");
    const id = line(raw.id, 64);
    if (!ID.test(id) || nodes.has(id)) return bad("Each tree node needs its own short id.");
    const label = line(raw.label, 160);
    if (!label) return bad(`Node "${id}" needs a label.`);
    nodes.set(id, {
      id,
      label,
      parent: raw.parent === undefined || raw.parent === null ? null : line(raw.parent, 64),
      owner: line(raw.owner, 60),
      status: NODE_STATES.includes(raw.status) ? raw.status : "queued",
      note: line(raw.note, 240),
    });
  }
  for (const node of nodes.values()) {
    if (node.parent !== null && !nodes.has(node.parent)) return bad(`Node "${node.id}" names a parent that is not in the tree.`);
    const walked = new Set([node.id]);
    for (let at = node.parent; at !== null; at = nodes.get(at).parent) {
      if (walked.has(at)) return bad(`Node "${node.id}" is inside a loop of parents.`);
      walked.add(at);
    }
  }
  return { ok: true, data: { nodes: [...nodes.values()] } };
}

function treeText(data) {
  const out = [];
  const walk = (parent, depth) => {
    for (const node of data.nodes.filter((candidate) => candidate.parent === parent)) {
      out.push(`${"  ".repeat(depth)}- ${node.label} [${node.status}]${node.owner ? ` · ${node.owner}` : ""}`);
      walk(node.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

const DIAGRAM_LANGUAGES = ["mermaid"];

function diagram(data) {
  const language = DIAGRAM_LANGUAGES.includes(data.language ?? "mermaid") ? "mermaid" : null;
  if (!language) return bad("A diagram's language must be mermaid.");
  const code = block(data.code, 20_000).trim();
  if (!code) return bad("A diagram needs its source in `code`.");
  return { ok: true, data: { language, code, caption: line(data.caption, 240) } };
}

/**
 * What each type is. `actions` are the only events a widget of that type may send; an action
 * marked `once` answers the widget, so no second answer is taken for the same version.
 */
export const WIDGET_TYPES = {
  chart: { label: "Chart", check: chart, text: chartText, actions: {} },
  diff: { label: "Proposed changes", check: diff, text: diffText, actions: { apply_changes: { once: true } } },
  approval: { label: "Approval", check: approval, text: approvalText, actions: { approve_once: { once: true }, approve_session: { once: true }, reject: { once: true } } },
  tree: { label: "Work tree", check: tree, text: treeText, actions: { pause_task: {}, resume_task: {}, retry_task: {} } },
  diagram: { label: "Diagram", check: diagram, text: (data) => data.code.split("\n"), actions: {} },
};

// ---------------------------------------------------------------------------------------------
// The envelope every widget arrives in.

/** Reads and checks one widget fence. Never throws: a payload that fails is `{ ok: false }`. */
export function parseWidget(source) {
  if (typeof source !== "string" || !source.trim()) return bad("The widget is empty.");
  if (new TextEncoder().encode(source).byteLength > MAX_WIDGET_BYTES) return bad("The widget is larger than 128 KiB.");
  let raw;
  try { raw = JSON.parse(source); } catch { return bad("The widget is not one valid JSON object."); }
  if (!isObject(raw)) return bad("The widget is not one JSON object.");
  const id = line(raw.widget_id, 80);
  if (!ID.test(id)) return bad("`widget_id` must be a short name of letters, digits, dots, dashes, colons or underscores.");
  const type = typeof raw.type === "string" ? raw.type.toLowerCase() : "";
  if (!Object.hasOwn(WIDGET_TYPES, type)) return bad(`\`type\` must be one of ${Object.keys(WIDGET_TYPES).join(", ")}.`);
  if (!Number.isInteger(raw.version) || raw.version < 1 || raw.version > 1_000_000) return bad("`version` must be a whole number from 1.");
  const title = line(raw.title, 120);
  if (!title) return bad("`title` is missing.");
  if (!LIFECYCLE_STATES.includes(raw.lifecycle_state)) return bad(`\`lifecycle_state\` must be one of ${LIFECYCLE_STATES.join(", ")}.`);
  const run = line(raw.source_run_id, 120);
  if (!run) return bad("`source_run_id` is missing: name the task or run this widget came from.");
  if (!isObject(raw.data)) return bad("`data` must be an object.");
  if (raw.theme_override !== undefined && !THEME_OVERRIDES.includes(raw.theme_override)) return bad(`\`theme_override\` must be one of ${THEME_OVERRIDES.join(", ")}.`);
  const widget = { id, type, version: raw.version, title, state: raw.lifecycle_state, run, theme: raw.theme_override ?? "app", data: null, message: "" };
  // A widget that is still loading, or that reports its own failure, has no finished data yet.
  if (widget.state === "loading") return { ok: true, widget };
  if (widget.state === "error") return { ok: true, widget: { ...widget, message: line(raw.data.message, 400) || "The AI reported that this widget failed." } };
  let checked;
  try { checked = WIDGET_TYPES[type].check(raw.data); } catch { checked = bad("The widget's data could not be read."); }
  if (!checked.ok) return checked;
  return { ok: true, widget: { ...widget, data: checked.data } };
}

/**
 * Tier 3: what to show as plain text when a widget fence cannot be drawn. It keeps whatever can
 * still be read (a title, the data as its type would say it) and falls back to the source.
 */
export function widgetFallback(source, error) {
  let raw = null;
  try { raw = JSON.parse(source); } catch { /* shown as it was written */ }
  if (!isObject(raw)) return { title: "Widget", reason: error, lines: String(source ?? "").split("\n").slice(0, 200) };
  const title = line(raw.title, 120) || "Widget";
  const type = typeof raw.type === "string" ? raw.type.toLowerCase() : "";
  if (isObject(raw.data) && Object.hasOwn(WIDGET_TYPES, type)) {
    try {
      const checked = WIDGET_TYPES[type].check(raw.data);
      if (checked.ok) return { title, reason: error, lines: WIDGET_TYPES[type].text(checked.data) };
    } catch { /* fall through to the data as written */ }
  }
  let lines;
  try { lines = JSON.stringify(raw.data ?? raw, null, 2).split("\n").slice(0, 200); } catch { lines = []; }
  return { title, reason: error, lines };
}

/** A parsed widget as plain text, for a screen reader, a copy or an AI that cannot see it drawn. */
export function widgetText(widget) {
  if (!widget.data) return [widget.message || "Loading…"];
  return WIDGET_TYPES[widget.type].text(widget.data);
}

// ---------------------------------------------------------------------------------------------
// Actions: what a click sends, and the router that decides whether it may be sent.

/** JSON with its keys in one order, so the same action always has the same key. */
function stable(value) {
  if (Array.isArray(value)) return `[${value.map(stable).join(",")}]`;
  if (isObject(value)) return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${stable(value[key])}`).join(",")}}`;
  return JSON.stringify(value ?? null);
}

/** The typed event for one click, or null when that widget's type has no such action. */
export function actionEvent(widget, action, payload = {}) {
  if (!Object.hasOwn(WIDGET_TYPES[widget.type]?.actions ?? {}, action) || !isObject(payload)) return null;
  const body = stable(payload);
  if (body.length > 4000) return null;
  return { widget_id: widget.id, version: widget.version, action, payload: JSON.parse(body), key: `${widget.id}@${widget.version}:${action}:${body}` };
}

/** The one line an action is delivered as. */
export function actionLine(event) {
  return `${ACTION_PREFIX} ${stable({ widget_id: event.widget_id, version: event.version, action: event.action, payload: event.payload })}`;
}

/** Reads an action line back, or null when the line is not one. */
export function readActionLine(text) {
  const at = typeof text === "string" ? text.indexOf(ACTION_PREFIX) : -1;
  if (at < 0) return null;
  let raw;
  try { raw = JSON.parse(text.slice(at + ACTION_PREFIX.length).split("\n")[0]); } catch { return null; }
  if (!isObject(raw) || !ID.test(line(raw.widget_id, 80)) || !Number.isInteger(raw.version) || typeof raw.action !== "string") return null;
  const payload = isObject(raw.payload) ? raw.payload : {};
  return { widget_id: raw.widget_id, version: raw.version, action: raw.action, payload, key: `${raw.widget_id}@${raw.version}:${raw.action}:${stable(payload)}` };
}

function closedFences(text) {
  const found = [];
  let open = null;
  for (const row of text.split("\n")) {
    const trimmed = row.trim();
    if (!open) {
      const start = trimmed.match(/^```([A-Za-z0-9_-]*)\s*$/);
      if (start) open = { lang: start[1], body: [] };
    } else if (trimmed === "```") {
      found.push({ lang: open.lang, code: open.body.join("\n") });
      open = null;
    } else {
      open.body.push(row);
    }
  }
  return found;
}

/**
 * What the conversation says about its widgets: the newest version of each one and who drew it,
 * and the actions the person has already sent. It is rebuilt from the messages, so it survives
 * a restart and is the same on every linked computer.
 */
export function indexWidgets(events) {
  const latest = new Map();
  const sent = new Map();
  for (const event of events.slice(-NEWEST_EVENTS)) {
    if (event.kind !== "message" || typeof event.text !== "string") continue;
    if (event.sender === "human") {
      if (!event.text.includes(ACTION_PREFIX)) continue;
      for (const row of event.text.split("\n")) {
        const action = readActionLine(row);
        if (!action) continue;
        const key = `${action.widget_id}@${action.version}`;
        sent.set(key, [...(sent.get(key) ?? []), { ...action, at: event.ts }]);
      }
      continue;
    }
    if (!event.text.includes("```")) continue;
    for (const fence of closedFences(event.text)) {
      if (!isWidgetLanguage(fence.lang)) continue;
      const parsed = parseWidget(fence.code);
      if (!parsed.ok) continue;
      const known = latest.get(parsed.widget.id);
      if (!known || parsed.widget.version >= known.version) latest.set(parsed.widget.id, { version: parsed.widget.version, sender: event.sender, eventId: event.id });
    }
  }
  return { latest, sent };
}

/**
 * Decides whether an action may go out, and sends it at most once.
 *
 * - `index()` is the newest `indexWidgets` result.
 * - `deliver(event, widget)` sends it and may return a promise.
 *
 * `dispatch` answers `{ ok: true }`, `{ ok: true, repeated: true }` for an action already sent,
 * or `{ ok: false, reason }` with reason `unknown-action`, `not-ready`, `superseded`, `answered`
 * or `failed`.
 */
export function createActionRouter({ index, deliver }) {
  const pending = new Set();
  return {
    async dispatch(widget, action, payload) {
      const event = actionEvent(widget, action, payload);
      if (!event) return { ok: false, reason: "unknown-action" };
      if (widget.state !== "ready" && widget.state !== "partial") return { ok: false, reason: "not-ready" };
      const { latest, sent } = index();
      if ((latest.get(widget.id)?.version ?? widget.version) > widget.version) return { ok: false, reason: "superseded" };
      const earlier = sent.get(`${widget.id}@${widget.version}`) ?? [];
      if (earlier.some((taken) => taken.key === event.key) || pending.has(event.key)) return { ok: true, repeated: true };
      const once = (name) => WIDGET_TYPES[widget.type].actions[name]?.once;
      const answering = `${widget.id}@${widget.version}:answer`;
      if (once(action) && (earlier.some((taken) => once(taken.action)) || pending.has(answering))) return { ok: false, reason: "answered" };
      pending.add(event.key);
      if (once(action)) pending.add(answering);
      try {
        await deliver(event, widget);
        return { ok: true };
      } catch {
        // Nothing was sent, so the person may try again.
        pending.delete(event.key);
        pending.delete(answering);
        return { ok: false, reason: "failed" };
      }
    },
  };
}
