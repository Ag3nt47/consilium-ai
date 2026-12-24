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
//
// The writer chooses `widget_id` and `version`, so neither can say which card was answered. An
// action also names the card itself (`cardRef`): the message it is in and a digest of its
// contents. An answer therefore never counts for another card, whoever posts it.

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
const csvCell = (value) => (/[",\n]/.test(String(value)) ? `"${String(value).replaceAll('"', '""')}"` : String(value));
const csv = (rows) => rows.map((row) => row.map(csvCell).join(",")).join("\n") + "\n";

export function chartCsv(data) {
  const xs = data.categories ? data.categories.map((_, index) => index) : [...new Set(data.series.flatMap((series) => series.points.map((point) => point.x)))].sort((a, b) => a - b);
  const rows = [[data.xLabel || "x", ...data.series.map((series) => series.name)]];
  for (const x of xs) {
    rows.push([data.categories ? data.categories[x] : x, ...data.series.map((series) => series.points.find((point) => point.x === x)?.y ?? "")]);
  }
  return csv(rows);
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

// A 3D object built from parametric parts, the way a simple CAD model is: solids placed and
// turned in space. Y is up and rotations are in degrees. Nothing here is geometry yet: the card
// (WidgetModel.tsx) turns each part into a mesh.
const MAX_PARTS = 200;
const size = (value, low = 1e-4, high = 1e4) => { const n = number(value); return n !== null && n >= low && n <= high ? n : null; };
const triple = (value, fallback, check = (n) => (number(n) !== null && Math.abs(n) <= 1e5 ? n : null)) => {
  if (value === undefined || value === null) return fallback;
  if (!Array.isArray(value) || value.length !== 3) return null;
  const out = value.map((n) => check(n));
  return out.includes(null) ? null : out;
};
const pairs = (value, least, most, firstLow) => {
  if (!Array.isArray(value) || value.length < least || value.length > most) return null;
  const out = value.map((point) => (Array.isArray(point) && point.length === 2 ? [number(point[0]), number(point[1])] : [null, null]));
  return out.some(([a, b]) => a === null || b === null || a < firstLow || Math.abs(a) > 1e4 || Math.abs(b) > 1e4) ? null : out;
};
const SHAPES = {
  box: (raw) => { const dims = triple(raw.size, null, size); return dims && { size: dims }; },
  sphere: (raw) => { const radius = size(raw.radius); return radius && { radius }; },
  cylinder: (raw) => {
    const radius = size(raw.radius), height = size(raw.height);
    const top = raw.radius_top === undefined ? radius : size(raw.radius_top, 0);
    return radius && height && top !== null && { radius, radiusTop: top, height };
  },
  cone: (raw) => { const radius = size(raw.radius), height = size(raw.height); return radius && height && { radius, height }; },
  torus: (raw) => { const radius = size(raw.radius), tube = size(raw.tube); return radius && tube && { radius, tube }; },
  capsule: (raw) => { const radius = size(raw.radius), height = size(raw.height); return radius && height && { radius, height }; },
  // A profile of [radius, y] points turned around the Y axis: a tire, a vase, a wheel rim.
  lathe: (raw) => { const profile = pairs(raw.profile, 2, 64, 0); return profile && { profile }; },
  // A flat outline of [x, y] points pushed out to a depth: a bracket, a plate, a gear blank.
  extrude: (raw) => { const outline = pairs(raw.outline, 3, 128, -1e4), depth = size(raw.depth); return outline && depth && { outline, depth }; },
};

function model(data) {
  if (!Array.isArray(data.parts) || !data.parts.length) return bad("A model needs at least one part.");
  if (data.parts.length > MAX_PARTS) return bad(`A model holds at most ${MAX_PARTS} parts.`);
  const parts = [];
  for (const raw of data.parts) {
    if (!isObject(raw)) return bad("Each model part must be an object.");
    const name = line(raw.name, 60) || `Part ${parts.length + 1}`;
    if (!Object.hasOwn(SHAPES, raw.shape)) return bad(`Part "${name}" needs a shape: ${Object.keys(SHAPES).join(", ")}.`);
    const dims = SHAPES[raw.shape](raw);
    if (!dims) return bad(`Part "${name}" has a missing or out-of-range size for a ${raw.shape}.`);
    const position = triple(raw.position, [0, 0, 0]);
    const rotation = triple(raw.rotation, [0, 0, 0]);
    if (!position || !rotation) return bad(`Part "${name}" needs position and rotation as three numbers each.`);
    const color = typeof raw.color === "string" && /^#[0-9a-fA-F]{6}$/.test(raw.color) ? raw.color.toLowerCase() : "";
    parts.push({ name, shape: raw.shape, ...dims, position, rotation, color });
  }
  return { ok: true, data: { units: line(data.units, 12), note: line(data.note, 240), parts } };
}

const modelText = (data) => [
  ...(data.note ? [data.note] : []),
  ...data.parts.map((part) => `${part.name}: ${part.shape} at ${part.position.join(", ")}${data.units ? ` ${data.units}` : ""}`),
];

function map(data) {
  const latitude = number(data.latitude), longitude = number(data.longitude);
  if (latitude === null || Math.abs(latitude) > 90) return bad("A map needs a latitude from -90 to 90.");
  if (longitude === null || Math.abs(longitude) > 180) return bad("A map needs a longitude from -180 to 180.");
  const zoom = data.zoom === undefined ? 6 : data.zoom;
  if (!Number.isInteger(zoom) || zoom < 1 || zoom > 19) return bad("A map's zoom must be a whole number from 1 (the world) to 19 (a building).");
  return { ok: true, data: { latitude, longitude, zoom, label: line(data.label, 120) } };
}

const mapText = (data) => [`${data.label || "Map"}: ${data.latitude}, ${data.longitude} (zoom ${data.zoom})`];

// ---------------------------------------------------------------------------------------------
// The everyday cards: a table, a board, a timeline, a grid of results, numbers, a vote, a form
// and a run of steps. Each is plain data with tight limits.

/** A list of objects that each carry their own short id. `build` returns the tidy item, or a sentence saying what is wrong. */
function idList(value, most, what, build) {
  if (!Array.isArray(value) || !value.length) return bad(`This card needs at least one ${what}.`);
  if (value.length > most) return bad(`This card holds at most ${most} ${what}s.`);
  const seen = new Set();
  const list = [];
  for (const raw of value) {
    if (!isObject(raw)) return bad(`Each ${what} must be an object.`);
    const id = line(raw.id, 64);
    if (!ID.test(id) || seen.has(id)) return bad(`Each ${what} needs its own short id.`);
    seen.add(id);
    const made = build(raw, id);
    if (typeof made === "string") return bad(made);
    list.push(made);
  }
  return { ok: true, list };
}
const cell = (value) => (typeof value === "number" && Number.isFinite(value) ? value : line(value, 200));
const names = (value, most) => (Array.isArray(value) && value.length && value.length <= most ? value.map((name) => line(name, 60)) : []);

function table(data) {
  const columns = names(data.columns, 12);
  if (!columns.length || columns.includes("")) return bad("A table needs 1 to 12 named columns.");
  if (!Array.isArray(data.rows) || data.rows.length > 300) return bad("A table needs its rows as a list, at most 300.");
  if (data.rows.some((row) => !Array.isArray(row) || row.length !== columns.length)) return bad("Each table row needs one cell for each column.");
  return { ok: true, data: { columns, rows: data.rows.map((row) => row.map(cell)), caption: line(data.caption, 240) } };
}
const tableText = (data) => [data.columns.join(" | "), ...data.rows.slice(0, 40).map((row) => row.join(" | ")), ...(data.rows.length > 40 ? [`… ${data.rows.length} rows`] : [])];
export const tableCsv = (data) => csv([data.columns, ...data.rows]);

function kanban(data) {
  const cards = new Set();
  const columns = idList(data.columns, 8, "board column", (raw, id) => {
    const title = line(raw.title, 60);
    if (!title) return `Column "${id}" needs a title.`;
    const list = [];
    for (const card of Array.isArray(raw.cards) ? raw.cards : []) {
      const cardId = isObject(card) ? line(card.id, 64) : "";
      const cardTitle = isObject(card) ? line(card.title, 160) : "";
      if (!ID.test(cardId) || cards.has(cardId) || !cardTitle) return "Each card needs its own short id and a title.";
      cards.add(cardId);
      if (cards.size > 120) return "A board holds at most 120 cards.";
      list.push({ id: cardId, title: cardTitle, owner: line(card.owner, 60), note: line(card.note, 200), tag: line(card.tag, 30) });
    }
    return { id, title, cards: list };
  });
  return columns.ok ? { ok: true, data: { columns: columns.list } } : columns;
}
const kanbanText = (data) => data.columns.flatMap((column) => [`${column.title} (${column.cards.length})`, ...column.cards.map((card) => `  - ${card.title}${card.owner ? ` · ${card.owner}` : ""}`)]);

const day = (value) => (typeof value === "string" && /^\d{4}-\d{2}-\d{2}$/.test(value) && !Number.isNaN(Date.parse(`${value}T00:00:00Z`)) ? value : null);

function timeline(data) {
  const items = idList(data.items, 60, "timeline item", (raw, id) => {
    const label = line(raw.label, 120);
    const start = day(raw.start);
    const end = day(raw.end ?? raw.start);
    if (!label || !start || !end || end < start) return `Item "${id}" needs a label, and start and end dates written YYYY-MM-DD.`;
    return { id, label, start, end, owner: line(raw.owner, 60), status: NODE_STATES.includes(raw.status) ? raw.status : "queued", milestone: raw.milestone === true };
  });
  return items.ok ? { ok: true, data: { items: items.list } } : items;
}
const timelineText = (data) => data.items.map((item) => `${item.label}: ${item.start}${item.end !== item.start ? ` to ${item.end}` : ""} [${item.status}]${item.owner ? ` · ${item.owner}` : ""}`);

const CELL_STATES = ["pass", "fail", "warn", "skip", "running", "none"];

function matrix(data) {
  const columns = names(data.columns, 16);
  if (!columns.length || columns.includes("")) return bad("A results grid needs 1 to 16 named columns.");
  if (!Array.isArray(data.rows) || !data.rows.length || data.rows.length > 100) return bad("A results grid needs 1 to 100 rows.");
  const rows = [];
  for (const raw of data.rows) {
    const label = isObject(raw) ? line(raw.label, 120) : "";
    if (!label || !Array.isArray(raw.cells) || raw.cells.length !== columns.length) return bad("Each grid row needs a label and one cell for each column.");
    const cells = raw.cells.map((value) => (isObject(value) ? { state: value.state, text: line(value.text, 80) } : { state: value, text: "" }));
    if (cells.some((value) => !CELL_STATES.includes(value.state))) return bad(`A grid cell's state must be one of ${CELL_STATES.join(", ")}.`);
    rows.push({ label, cells });
  }
  return { ok: true, data: { columns, rows } };
}
const matrixText = (data) => data.rows.map((row) => `${row.label}: ${row.cells.map((value, index) => `${data.columns[index]} ${value.state}`).join(", ")}`);

const STAT_STATES = ["ok", "warn", "bad", "none"];

function stats(data) {
  if (!Array.isArray(data.items) || !data.items.length || data.items.length > 24) return bad("A numbers card needs 1 to 24 items.");
  const items = [];
  for (const raw of data.items) {
    const label = isObject(raw) ? line(raw.label, 60) : "";
    const value = isObject(raw) ? cell(raw.value) : "";
    if (!label || value === "") return bad("Each number needs a label and a value.");
    const percent = raw.percent === undefined ? null : number(raw.percent);
    if (raw.percent !== undefined && (percent === null || percent < 0 || percent > 100)) return bad(`"${label}" has a percent outside 0 to 100.`);
    items.push({ label, value, unit: line(raw.unit, 12), percent, state: STAT_STATES.includes(raw.state) ? raw.state : "none", note: line(raw.note, 120) });
  }
  return { ok: true, data: { items } };
}
const statsText = (data) => data.items.map((item) => `${item.label}: ${item.value}${item.unit}${item.percent !== null ? ` (${item.percent}%)` : ""}`);

function poll(data) {
  const question = line(data.question, 300);
  if (!question) return bad("A vote needs its question.");
  const options = idList(data.options, 12, "option", (raw, id) => {
    const label = line(raw.label, 160);
    return label ? { id, label, note: line(raw.note, 200) } : `Option "${id}" needs a label.`;
  });
  return options.ok ? { ok: true, data: { question, options: options.list, multiple: data.multiple === true } } : options;
}
const pollText = (data) => [data.question, ...data.options.map((option) => `- ${option.label}`)];

const FIELD_KINDS = ["text", "textarea", "number", "select", "checkbox"];
// A form goes into the chat as ordinary text, which is no place for a secret.
const SECRET = /pass(word|phrase|code)|secret|api[ _-]?key|token|credential|\bpin\b|ssn|card number/i;

function form(data) {
  const fields = idList(data.fields, 16, "form field", (raw, id) => {
    const label = line(raw.label, 120);
    const kind = FIELD_KINDS.includes(raw.kind ?? "text") ? raw.kind ?? "text" : null;
    if (!label || !kind) return `Field "${id}" needs a label and a kind: ${FIELD_KINDS.join(", ")}.`;
    if (SECRET.test(`${id} ${label}`)) return "A form must not ask for a password, key or other secret.";
    const options = kind === "select" ? names(raw.options, 30).filter(Boolean) : [];
    if (kind === "select" && options.length < 2) return `Field "${id}" needs 2 to 30 options.`;
    const value = kind === "checkbox" ? raw.value === true : kind === "number" ? number(raw.value) ?? "" : kind === "textarea" ? block(raw.value, 2000) : line(raw.value, 300);
    return { id, label, kind, options, value: kind === "select" && !options.includes(value) ? options[0] : value, placeholder: line(raw.placeholder, 120), required: raw.required === true };
  });
  return fields.ok ? { ok: true, data: { intro: line(data.intro, 300), submit: line(data.submit_label, 40) || "Send", fields: fields.list } } : fields;
}
const formText = (data) => [...(data.intro ? [data.intro] : []), ...data.fields.map((field) => `${field.label}${field.required ? " (required)" : ""}: ${field.kind === "select" ? field.options.join(" / ") : field.kind}`)];

const STEP_STATES = ["done", "doing", "todo", "failed", "skipped"];

function steps(data) {
  const list = idList(data.steps, 60, "step", (raw, id) => {
    const title = line(raw.title, 160);
    if (!title) return `Step "${id}" needs a title.`;
    return { id, title, state: STEP_STATES.includes(raw.state) ? raw.state : "todo", command: block(raw.command, 2000), output: block(raw.output, 4000), seconds: number(raw.seconds) };
  });
  return list.ok ? { ok: true, data: { steps: list.list } } : list;
}
const stepsText = (data) => data.steps.map((step, index) => `${index + 1}. ${step.title} [${step.state}]${step.command ? ` — ${step.command.split("\n")[0]}` : ""}`);

/**
 * What each type is. `actions` are the only events a widget of that type may send; an action
 * marked `once` answers the widget, so no second answer is taken for the same card.
 */
export const WIDGET_TYPES = {
  chart: { label: "Chart", check: chart, text: chartText, actions: {} },
  diff: { label: "Proposed changes", check: diff, text: diffText, actions: { apply_changes: { once: true } } },
  approval: { label: "Approval", check: approval, text: approvalText, actions: { approve_once: { once: true }, approve_session: { once: true }, reject: { once: true } } },
  tree: { label: "Work tree", check: tree, text: treeText, actions: { pause_task: {}, resume_task: {}, retry_task: {} } },
  diagram: { label: "Diagram", check: diagram, text: (data) => data.code.split("\n"), actions: {} },
  model: { label: "3D model", check: model, text: modelText, actions: {} },
  map: { label: "Map", check: map, text: mapText, actions: {} },
  table: { label: "Table", check: table, text: tableText, actions: {} },
  kanban: { label: "Board", check: kanban, text: kanbanText, actions: { move_card: {} } },
  timeline: { label: "Timeline", check: timeline, text: timelineText, actions: {} },
  matrix: { label: "Results", check: matrix, text: matrixText, actions: {} },
  stats: { label: "Numbers", check: stats, text: statsText, actions: {} },
  poll: { label: "Vote", check: poll, text: pollText, actions: { vote: { once: true } } },
  form: { label: "Form", check: form, text: formText, actions: { submit: { once: true } } },
  steps: { label: "Steps", check: steps, text: stepsText, actions: { retry_step: {} } },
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
  const widget = { id, type, version: raw.version, title, state: raw.lifecycle_state, run, theme: raw.theme_override ?? "app", data: null, message: "", digest: digest(stable(raw)) };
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

/** A short fingerprint of a widget's contents (cyrb53). It tells the cards of one message apart. */
function digest(text) {
  let a = 0xdeadbeef;
  let b = 0x41c6ce57;
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    a = Math.imul(a ^ code, 2654435761);
    b = Math.imul(b ^ code, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return (4294967296 * (2097151 & b) + (a >>> 0)).toString(36);
}

const CARD = /^[A-Za-z0-9._-]{1,128}~[a-z0-9]{1,12}$/;

/**
 * Which card this is: the message it was posted in and what it says. A linked computer keeps its
 * own id for a copied message, so the id is the one the message has where it was written.
 */
export function cardRef(event, widget) {
  const origin = event.source_event ? event.source_event.slice(event.source_event.lastIndexOf("/") + 1) : event.id;
  return `${origin}~${widget.digest}`;
}

/**
 * The one action every card takes: asking, in your own words, for it to be changed. Any AI you
 * address may answer by posting the card again with a higher version, so a card (a model, a
 * world, a board) is something you and the council work on together.
 */
export const CHANGE_ACTION = "request_change";

/** The typed event for one click on `card`, or null when that widget's type has no such action. */
export function actionEvent(widget, card, action, payload = {}) {
  if (!isObject(payload) || !CARD.test(card)) return null;
  if (action === CHANGE_ACTION) {
    const text = block(payload.text, 2000).trim();
    if (!text) return null;
    payload = { text };
  } else if (!Object.hasOwn(WIDGET_TYPES[widget.type]?.actions ?? {}, action)) return null;
  const body = stable(payload);
  if (body.length > 4000) return null;
  return { widget_id: widget.id, version: widget.version, card, action, payload: JSON.parse(body), key: `${card}:${action}:${body}` };
}

/** How an AI is addressed, here or on a linked computer; the same rule as `handle` in prompt.rs. */
function handleOf({ sender, via }) {
  if (!via) return `@${sender}`;
  const slug = via.toLowerCase().replace(/[^\p{Alphabetic}\p{N}]+/gu, "-").replace(/^-|-$/g, "");
  return slug ? `@${sender}-${slug}` : null;
}

/**
 * The message an action is delivered as: one line, after the handle of the AI it is for. Without a
 * handle, the AIs on a linked computer would take the answer as addressed to them too. An @ in an answer's own values is escaped, because a name written
 * there would otherwise take the message to a different AI.
 */
export function actionLine(event, author) {
  const body = stable({ widget_id: event.widget_id, version: event.version, card: event.card, action: event.action, payload: event.payload });
  if (event.action === CHANGE_ACTION) return `${ACTION_PREFIX} ${body}`;
  const to = author ? handleOf(author) : "";
  if (to === null) throw new Error("That computer has no name to address.");
  return `${to ? `${to} ` : ""}${ACTION_PREFIX} ${body.replaceAll("@", "\\u0040")}`;
}

/**
 * Reads an action back from a message, or null when the message is anything else. The action has
 * to be the whole message: the same line inside a command's output, a quotation or a pasted file
 * was not clicked by anyone.
 */
export function readActionLine(text) {
  const whole = typeof text === "string" ? /^(?:@\S+ )?WIDGET-ACTION: (\{.*\})$/.exec(text.trim()) : null;
  if (!whole) return null;
  let raw;
  try { raw = JSON.parse(whole[1]); } catch { return null; }
  if (!isObject(raw) || !ID.test(line(raw.widget_id, 80)) || !Number.isInteger(raw.version) || typeof raw.action !== "string") return null;
  if (typeof raw.card !== "string" || !CARD.test(raw.card)) return null;
  const payload = isObject(raw.payload) ? raw.payload : {};
  return { widget_id: raw.widget_id, version: raw.version, card: raw.card, action: raw.action, payload, key: `${raw.card}:${raw.action}:${stable(payload)}` };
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
 * What the conversation says about its widgets: the newest version of each one, the newest card
 * each AI posted under one name and version, and the actions the person has already sent, by
 * card. It is rebuilt from the messages, so it survives a restart and is the same on every
 * linked computer.
 */
export function indexWidgets(events) {
  const latest = new Map();
  const newest = new Map();
  const sent = new Map();
  for (const event of events.slice(-NEWEST_EVENTS)) {
    if (event.kind !== "message" || typeof event.text !== "string") continue;
    if (event.sender === "human") {
      const action = readActionLine(event.text);
      if (action) sent.set(action.card, [...(sent.get(action.card) ?? []), { ...action, at: event.ts }]);
      continue;
    }
    if (!event.text.includes("```")) continue;
    for (const fence of closedFences(event.text)) {
      if (!isWidgetLanguage(fence.lang)) continue;
      const parsed = parseWidget(fence.code);
      if (!parsed.ok) continue;
      const { id, version } = parsed.widget;
      const card = cardRef(event, parsed.widget);
      if (version >= (latest.get(id)?.version ?? 0)) latest.set(id, { version, card });
      newest.set(sameName(parsed.widget, event), card);
    }
  }
  return { latest, newest, sent };
}

const sameName = (widget, author) => JSON.stringify([widget.id, widget.version, author.sender, author.via ?? ""]);

/**
 * Whether a newer card stands in for this one: a higher version from any AI, or the same version
 * posted again by the same AI. Two AIs that chose the same name and version have two cards.
 */
export function isReplaced(index, widget, card, author) {
  return (index.latest.get(widget.id)?.version ?? 0) > widget.version || (index.newest.get(sameName(widget, author)) ?? card) !== card;
}

/**
 * Decides whether an action may go out, and sends it at most once.
 *
 * - `index()` is the newest `indexWidgets` result.
 * - `deliver(event, author)` sends it to the AI that drew the card and may return a promise.
 *
 * `dispatch` answers `{ ok: true }`, `{ ok: true, repeated: true }` for an action already sent,
 * or `{ ok: false, reason }` with reason `unknown-action`, `not-ready`, `superseded`, `answered`
 * or `failed`.
 */
export function createActionRouter({ index, deliver }) {
  const pending = new Set();
  return {
    async dispatch(widget, card, author, action, payload) {
      const event = actionEvent(widget, card, action, payload);
      if (!event) return { ok: false, reason: "unknown-action" };
      if (widget.state !== "ready" && widget.state !== "partial") return { ok: false, reason: "not-ready" };
      const now = index();
      if (isReplaced(now, widget, card, author)) return { ok: false, reason: "superseded" };
      const earlier = now.sent.get(card) ?? [];
      if (earlier.some((taken) => taken.key === event.key) || pending.has(event.key)) return { ok: true, repeated: true };
      const once = (name) => WIDGET_TYPES[widget.type].actions[name]?.once;
      const answering = `${card}:answer`;
      if (once(action) && (earlier.some((taken) => once(taken.action)) || pending.has(answering))) return { ok: false, reason: "answered" };
      pending.add(event.key);
      if (once(action)) pending.add(answering);
      try {
        await deliver(event, author);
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
