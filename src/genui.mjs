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

import { extraWidgetTypes } from "./cards/index.mjs";
import { animeSheets, celChecks } from "./cel-check.mjs";
export { animeSheets };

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

/** A fence that changes a widget already in the conversation by naming only what is different. */
export const WIDGET_EDIT_LANGUAGES = new Set(["widget-edit"]);
export function isWidgetEditLanguage(language) {
  return WIDGET_EDIT_LANGUAGES.has(String(language ?? "").toLowerCase());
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
const MAX_PARTS = 400;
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
  // A smooth limb or body: a path of [x, y, z, radius] points (a fifth number makes the section
  // an oval: its height radius), joined by a rounded skin. A torso, a neck, a tail, a leg.
  loft: (raw) => {
    if (!Array.isArray(raw.path) || raw.path.length < 2 || raw.path.length > 24) return null;
    const path = [];
    for (const point of raw.path) {
      if (!Array.isArray(point) || (point.length !== 4 && point.length !== 5)) return null;
      const [x, y, z] = point.slice(0, 3).map((n) => (number(n) !== null && Math.abs(n) <= 1e5 ? n : null));
      const wide = size(point[3]), tall = point.length === 5 ? size(point[4]) : wide;
      if (x === null || y === null || z === null || !wide || !tall) return null;
      path.push([x, y, z, wide, tall]);
    }
    // Which way "wide" points where the path begins: a ribbon, a lock of hair or a cape lies flat along it.
    const side = raw.side === undefined ? null : triple(raw.side, null);
    if (raw.side !== undefined && (!side || !side.some((n) => n !== 0))) return null;
    // `level` keeps every section flat, like slices laid on one another: a head, a hull, a jar that leans.
    return { path, ...(side ? { side } : {}), ...(raw.level === true ? { level: true } : {}) };
  },
};

/** The world around a model: a sky, a sun that casts shadows, a sea, a haze. Every part of it is a number or a colour. */
function surroundings(value) {
  if (!isObject(value)) return null;
  const sky = Array.isArray(value.sky) && value.sky.length === 2 && hex(value.sky[0]) && hex(value.sky[1]) ? [hex(value.sky[0]), hex(value.sky[1])] : null;
  const sun = triple(value.sun, null);
  const water = isObject(value.water) && number(value.water.level) !== null && Math.abs(value.water.level) <= 1e5
    ? { level: value.water.level, color: hex(value.water.color) || "#1d7fa6" } : null;
  return {
    sky, sun: sun && sun.some((n) => n !== 0) ? sun : null, shadows: value.shadows !== false, water,
    haze: within(value.haze, 0, 1, 0), light: within(value.light, 0.2, 3, 1),
    // The light's own colour and the colour of what it does not reach: the two tones of the anime look.
    sunColor: hex(value.sun_color), shade: hex(value.shade), stars: within(value.stars, 0, 1, 0), disc: value.disc !== false,
  };
}

/** Where the model is first seen from. */
function viewpoint(value) {
  if (!isObject(value)) return null;
  const from = triple(value.from, null), to = triple(value.to, null);
  return from && to && from.some((n, i) => n !== to[i]) ? { from, to } : null;
}

const DETAILS = ["low", "medium", "high"];
const STYLES = ["realistic", "cartoon", "anime"];
/** What a drawn face can feel, and the shapes its eyes come in (anime-face.ts draws them). */
export const FACE_MOODS = ["neutral", "gentle", "happy", "joy", "sad", "crying", "worried", "afraid", "surprised", "determined", "angry", "awe", "calm"];
const EYE_SHAPES = ["round", "soft", "sharp", "bead"];
/** A face drawn on the front (+Z) of a part: colours and proportions. The skin is the part's own colour. */
function faceStyle(value, skin) {
  if (!isObject(value)) return null;
  const eyes = hex(value.eyes) || "#4a6fb0";
  const lines = hex(value.lines) || "#2a1c2c";
  return {
    skin: skin || "#f3d3bd", eyes, glint: hex(value.glint) || eyes, lines, brows: hex(value.brows) || lines, blush: hex(value.blush),
    shape: EYE_SHAPES.includes(value.shape) ? value.shape : "round", size: within(value.size, 0.3, 2, 1), gap: within(value.gap, 0.1, 0.8, 0.42),
    height: within(value.height, 0.1, 0.9, 0.42), mouth: within(value.mouth, 0.1, 1.2, 0.5), brow: within(value.brow, 0.2, 3, 1), freckles: value.freckles === true,
  };
}
const PATTERNS = ["none", "stripes", "spots", "scales", "checker", "hide", "noise"];
const MAX_CLIPS = 12;
const MAX_TRACKS = 80;
const MAX_KEYS = 40;
const MAX_SOUNDS = 16;
const MAX_LAYERS = 4;
const MAX_NOTES = 256;
const WAVES = ["sine", "square", "sawtooth", "triangle", "noise"];
const DRUMS = ["kick", "snare", "hat"];
const FILTERS = ["lowpass", "highpass", "bandpass"];
const hex = (value) => (typeof value === "string" && /^#[0-9a-fA-F]{6}$/.test(value) ? value.toLowerCase() : "");
const within = (value, low, high, fallback) => { const n = number(value); return n === null ? fallback : Math.min(high, Math.max(low, n)); };

/** Keys of `[seconds, x, y, z]`, in order of time and inside the clip. */
function keys(value, duration) {
  if (value === undefined || value === null) return null;
  if (!Array.isArray(value) || !value.length || value.length > MAX_KEYS) return "bad";
  const out = [];
  for (const key of value) {
    if (!Array.isArray(key) || key.length !== 4 || key.some((n) => number(n) === null || Math.abs(n) > 1e5)) return "bad";
    if (key[0] < 0 || key[0] > duration + 1e-6 || (out.length && key[0] <= out[out.length - 1][0])) return "bad";
    out.push(key.slice());
  }
  return out;
}

/** Named movements: for each part that moves, where it is turned to (degrees) or placed at given seconds. */
function animations(value, ids, sounds) {
  if (value === undefined || value === null) return { ok: true, list: [] };
  if (!Array.isArray(value) || value.length > MAX_CLIPS) return bad(`A model holds at most ${MAX_CLIPS} animations.`);
  const seen = new Set();
  const list = [];
  for (const raw of value) {
    if (!isObject(raw)) return bad("Each animation must be an object.");
    const id = line(raw.id, 64);
    if (!ID.test(id) || seen.has(id)) return bad("Each animation needs its own short id.");
    seen.add(id);
    const duration = size(raw.duration, 0.1, 30);
    if (!duration) return bad(`Animation "${id}" needs a duration from 0.1 to 30 seconds.`);
    if (!Array.isArray(raw.tracks) || !raw.tracks.length || raw.tracks.length > MAX_TRACKS) return bad(`Animation "${id}" needs 1 to ${MAX_TRACKS} tracks.`);
    const tracks = [];
    const moved = new Set();
    for (const track of raw.tracks) {
      const part = isObject(track) ? line(track.part, 64) : "";
      if (!ids.has(part)) return bad(`Animation "${id}" moves a part that is not in the model: "${part}".`);
      if (moved.has(part)) return bad(`Animation "${id}" has two tracks for "${part}".`);
      moved.add(part);
      const rotation = keys(track.rotation, duration), position = keys(track.position, duration), scale = keys(track.scale, duration);
      if (Array.isArray(scale) && scale.some((key) => key.slice(1).some((n) => n < 0.001 || n > 100))) return bad(`In animation "${id}", "${part}" is stretched by a number outside 0.001 to 100.`);
      if (rotation === "bad" || position === "bad" || scale === "bad" || (!rotation && !position && !scale)) {
        return bad(`In animation "${id}", "${part}" needs rotation, position or scale keys, each [seconds, x, y, z], in order and within the duration (at most ${MAX_KEYS}).`);
      }
      tracks.push({ part, rotation, position, scale });
    }
    const events = [];
    if (Array.isArray(raw.events) && raw.events.length > 24) return bad(`Animation "${id}" has too many sound events: 24 is the most.`);
    for (const event of Array.isArray(raw.events) ? raw.events : []) {
      const at = isObject(event) ? number(event.at) : null;
      const sound = isObject(event) ? line(event.sound, 64) : "";
      if (at === null || at < 0 || at > duration || !sounds.has(sound)) return bad(`Animation "${id}" has an event that needs a time within it and a sound from the model's sounds.`);
      events.push({ at, sound });
    }
    list.push({ id, name: line(raw.name, 40) || id, duration, loop: raw.loop !== false, ease: raw.ease === true, tracks, events });
  }
  return { ok: true, list };
}

/**
 * Sound effects, each described and never loaded: up to four layers of a wave or noise whose pitch
 * slides from one frequency to another, with a fade in and out, and optionally a filter that
 * sweeps and a vibrato.
 */
function soundEffects(value) {
  if (value === undefined || value === null) return { ok: true, list: [] };
  if (!Array.isArray(value) || value.length > MAX_SOUNDS) return bad(`A model holds at most ${MAX_SOUNDS} sounds.`);
  const seen = new Set();
  const list = [];
  for (const raw of value) {
    if (!isObject(raw)) return bad("Each sound must be an object.");
    const id = line(raw.id, 64);
    if (!ID.test(id) || seen.has(id)) return bad("Each sound needs its own short id.");
    seen.add(id);
    if (!Array.isArray(raw.layers) || !raw.layers.length || raw.layers.length > MAX_LAYERS) return bad(`Sound "${id}" needs 1 to ${MAX_LAYERS} layers.`);
    const layers = [];
    for (const layer of raw.layers) {
      if (!isObject(layer) || !WAVES.includes(layer.wave)) return bad(`Each layer of sound "${id}" needs a wave: ${WAVES.join(", ")}.`);
      const length = size(layer.length, 0.02, 6);
      if (!length) return bad(`Each layer of sound "${id}" needs a length from 0.02 to 6 seconds.`);
      const from = within(layer.from, 20, 12_000, 220);
      const filter = isObject(layer.filter) && FILTERS.includes(layer.filter.type)
        ? { type: layer.filter.type, from: within(layer.filter.from, 20, 16_000, 1200), to: within(layer.filter.to ?? layer.filter.from, 20, 16_000, 1200) } : null;
      const vibrato = isObject(layer.vibrato) ? { rate: within(layer.vibrato.rate, 0.1, 60, 6), depth: within(layer.vibrato.depth, 0, 2000, 10) } : null;
      layers.push({
        wave: layer.wave, from, to: within(layer.to ?? layer.from, 20, 12_000, from), start: within(layer.start, 0, 6, 0), length,
        volume: within(layer.volume, 0, 1, 0.5), attack: within(layer.attack, 0, 3, 0.01), release: within(layer.release, 0, 5, Math.min(0.2, length / 2)), filter, vibrato,
      });
    }
    const duration = Math.max(...layers.map((layer) => layer.start + layer.length));
    if (duration > 8) return bad(`Sound "${id}" is longer than 8 seconds.`);
    list.push({ id, name: line(raw.name, 40) || id, duration, layers });
  }
  return { ok: true, list };
}

const NOTE = /^([A-Ga-g])([#b]?)(-?\d)$/;
const SEMITONE = { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 };
/** "A4" or a MIDI number, as a MIDI number; null when it is neither. */
export function noteNumber(value) {
  if (typeof value === "number") return Number.isInteger(value) && value >= 0 && value <= 127 ? value : null;
  const found = typeof value === "string" ? NOTE.exec(value.trim()) : null;
  if (!found) return null;
  const midi = 12 * (Number(found[3]) + 1) + SEMITONE[found[1].toLowerCase()] + (found[2] === "#" ? 1 : found[2] === "b" ? -1 : 0);
  return midi >= 0 && midi <= 127 ? midi : null;
}

/** A loop of music: a tempo and up to six tracks of notes, each `[beat, note, beats]`. A drum track's notes need only the beat. */
function music(value) {
  if (value === undefined || value === null) return { ok: true, music: null };
  if (!isObject(value)) return bad("A model's music must be an object.");
  const tempo = size(value.tempo, 40, 240);
  if (!tempo) return bad("Music needs a tempo from 40 to 240 beats a minute.");
  if (!Array.isArray(value.tracks) || !value.tracks.length || value.tracks.length > 6) return bad("Music needs 1 to 6 tracks.");
  const tracks = [];
  let end = 0;
  for (const raw of value.tracks) {
    const wave = isObject(raw) && (WAVES.includes(raw.wave) || DRUMS.includes(raw.wave)) ? raw.wave : null;
    if (!wave || wave === "noise") return bad(`Each music track needs a wave: ${[...WAVES.filter((name) => name !== "noise"), ...DRUMS].join(", ")}.`);
    if (!Array.isArray(raw.notes) || !raw.notes.length || raw.notes.length > MAX_NOTES) return bad(`Each music track needs 1 to ${MAX_NOTES} notes.`);
    const drum = DRUMS.includes(wave);
    const notes = [];
    for (const note of raw.notes) {
      const beat = number(Array.isArray(note) ? note[0] : note);
      const midi = drum ? 0 : Array.isArray(note) ? noteNumber(note[1]) : null;
      const beats = drum ? 0.25 : Array.isArray(note) ? size(note[2] ?? 1, 0.05, 64) : null;
      if (beat === null || beat < 0 || beat >= 1024 || midi === null || !beats) {
        return bad(drum ? "A drum track's notes are beats, each a number from 0." : "Each note is [beat, note, beats], with the note like \"E2\" or \"F#3\".");
      }
      notes.push({ beat, midi, beats });
      end = Math.max(end, beat + beats);
    }
    // How a note is played: `attack` and `release` in seconds, and `pluck`, which lets it die away as a struck string does.
    tracks.push({ wave, volume: within(raw.volume, 0, 1, 0.4), attack: within(raw.attack, 0.002, 4, 0.01), release: within(raw.release, 0.01, 4, 0.08), pluck: raw.pluck === true, notes });
  }
  const beats = size(value.beats, 1, 1024) ?? Math.max(1, Math.ceil(end));
  if ((beats * 60) / tempo > 120) return bad("One loop of music lasts at most two minutes.");
  return { ok: true, music: { name: line(value.name, 60), tempo, beats, volume: within(value.volume, 0, 1, 0.5), echo: within(value.echo, 0, 1, 0), tracks } };
}

function model(data) {
  if (!Array.isArray(data.parts) || !data.parts.length) return bad("A model needs at least one part.");
  if (data.parts.length > MAX_PARTS) return bad(`A model holds at most ${MAX_PARTS} parts.`);
  const parts = [];
  const ids = new Set();
  for (const raw of data.parts) {
    if (!isObject(raw)) return bad("Each model part must be an object.");
    const name = line(raw.name, 60) || `Part ${parts.length + 1}`;
    if (!Object.hasOwn(SHAPES, raw.shape)) return bad(`Part "${name}" needs a shape: ${Object.keys(SHAPES).join(", ")}.`);
    const dims = SHAPES[raw.shape](raw);
    if (!dims) return bad(`Part "${name}" has a missing or out-of-range size for a ${raw.shape}.`);
    const position = triple(raw.position, [0, 0, 0]);
    const rotation = triple(raw.rotation, [0, 0, 0]);
    // `offset` moves the solid away from the part's own point, which is where it turns: a leg's
    // point is its hip, and its solid hangs below.
    const offset = triple(raw.offset, [0, 0, 0]);
    const scale = triple(raw.scale, [1, 1, 1], (n) => size(n, 0.01, 100));
    if (!position || !rotation || !offset) return bad(`Part "${name}" needs position, rotation and offset as three numbers each.`);
    if (!scale) return bad(`Part "${name}" needs its scale as three numbers from 0.01 to 100.`);
    // A part with no id of its own gets "part-" and its place in the list, so it can still be told apart.
    const id = raw.id === undefined ? `part-${parts.length + 1}` : line(raw.id, 64);
    if (!ID.test(id) || ids.has(id)) return bad(`Part "${name}" needs an id of its own.`);
    ids.add(id);
    const parent = raw.parent === undefined || raw.parent === null ? null : line(raw.parent, 64);
    const pattern = PATTERNS.includes(raw.pattern) ? raw.pattern : "none";
    parts.push({
      // Scenery is the world around the model: it is drawn, and left out of the files a model is saved as.
      id, name, parent, scenery: raw.scenery === true, shape: raw.shape, ...dims, position, rotation, offset, scale, color: hex(raw.color),
      color2: hex(raw.color2), pattern, patternScale: within(raw.pattern_scale, 0.1, 50, 4),
      roughness: within(raw.roughness, 0, 1, 0.6), metalness: within(raw.metalness, 0, 1, 0.08),
      // A lamp or a star keeps its own colour in the dark; glass and a beam of light can be seen through.
      glow: raw.glow === true, opacity: within(raw.opacity, 0.02, 1, 1), face: faceStyle(raw.face, hex(raw.color)),
    });
    if (parts.filter((part) => part.face).length > 4) return bad("A model has at most 4 faces.");
  }
  // A part hangs from its parent and moves with it. No part may be its own ancestor.
  const byId = new Map(parts.map((part) => [part.id, part]));
  for (const part of parts) {
    if (part.parent !== null && !byId.has(part.parent)) return bad(`Part "${part.name}" hangs from a part that is not in the model: "${part.parent}".`);
    let depth = 0;
    for (let up = part; up.parent !== null; up = byId.get(up.parent)) {
      depth += 1;
      if (depth > 24 || up.parent === part.id) return bad(`Part "${part.name}" hangs from itself, or its chain of parents is longer than 24.`);
    }
  }
  const sounds = soundEffects(data.sounds);
  if (!sounds.ok) return sounds;
  const clips = animations(data.animations, ids, new Set(sounds.list.map((sound) => sound.id)));
  if (!clips.ok) return clips;
  const song = music(data.music);
  if (!song.ok) return song;
  return {
    ok: true,
    data: {
      units: line(data.units, 12), note: line(data.note, 240), parts,
      detail: DETAILS.includes(data.detail) ? data.detail : "high", shading: data.shading === "flat" ? "flat" : "smooth", ground: data.ground === true,
      style: STYLES.includes(data.style) ? data.style : "realistic", scene: surroundings(data.scene), camera: viewpoint(data.camera),
      animations: clips.list, sounds: sounds.list, music: song.music,
    },
  };
}

const modelText = (data) => [
  ...(data.note ? [data.note] : []),
  ...data.parts.map((part) => `${part.name}: ${part.shape} at ${part.position.join(", ")}${data.units ? ` ${data.units}` : ""}${part.parent ? ` (on ${part.parent})` : ""}`),
  ...data.animations.map((clip) => `Animation ${clip.name}: ${clip.duration} s${clip.loop ? ", loops" : ""}, moves ${clip.tracks.length} part${clip.tracks.length === 1 ? "" : "s"}`),
  ...data.sounds.map((sound) => `Sound ${sound.name}: ${Math.round(sound.duration * 100) / 100} s`),
  ...(data.music ? [`Music${data.music.name ? ` ${data.music.name}` : ""}: ${data.music.tempo} beats a minute, ${data.music.tracks.length} track${data.music.tracks.length === 1 ? "" : "s"}`] : []),
];

// ---------------------------------------------------------------------------------------------
// A film: shots in order, each a set, the characters in it, a camera and what is said and heard.
// Characters and sets are model cards of the same conversation, named by `widget_id` the way a
// dashboard names its cards, so a character is designed, checked and edited as itself and the
// film always shows its newest version.

const MAX_CAST = 12;
const MAX_SHOTS = 40;
const MAX_FILM_SECONDS = 180;
export const FILM_CUTS = ["cut", "dissolve", "black", "white", "wipe"];
export const FILM_EFFECTS = ["speed", "focus", "impact", "flash", "petals", "snow", "rain", "sparkles", "fade"];
export const FILM_WORDS = ["subtitle", "bubble", "title", "caption"];

/** One value, or keys of `[seconds, value]` within a shot. Every kind of thing that moves in a film is written this way. */
function moving(value, seconds, width, most, low = -1e5, high = 1e5) {
  if (value === undefined || value === null) return null;
  const fine = (n) => number(n) !== null && n >= low && n <= high;
  if (width === 1 && number(value) !== null) return fine(value) ? [[0, value]] : "bad";
  if (!Array.isArray(value) || !value.length) return "bad";
  if (width > 1 && value.length === width && value.every((n) => number(n) !== null)) return value.every(fine) ? [[0, ...value]] : "bad";
  if (value.length > most) return "bad";
  const out = [];
  for (const key of value) {
    if (!Array.isArray(key) || key.length !== width + 1 || number(key[0]) === null || !key.slice(1).every(fine)) return "bad";
    if (key[0] < 0 || key[0] > seconds + 1e-6 || (out.length && key[0] <= out[out.length - 1][0])) return "bad";
    out.push(key.slice());
  }
  return out;
}

/** What of a set's surroundings one shot changes: only the fields it gives. */
function changedSurroundings(value) {
  const whole = surroundings(value);
  if (!whole) return {};
  const named = { sun_color: "sunColor" };
  const given = Object.keys(value).map((field) => named[field] ?? field);
  return Object.fromEntries(Object.entries(whole).filter(([field, made]) => given.includes(field) && made !== null && made !== ""));
}

/** One character in one shot: where it stands, which way it faces, and what it does and feels from which second. */
function actor(raw, seconds, cast, shot) {
  const who = isObject(raw) ? line(raw.who, 64) : "";
  if (!cast.has(who)) return `Shot "${shot}" has an actor that is not in the cast: "${who}".`;
  const at = moving(raw.at, seconds, 3, 24), turn = moving(raw.turn, seconds, 1, 24), tilt = triple(raw.tilt, [0, 0, 0]), size_ = moving(raw.size, seconds, 1, 12, 0.01, 100);
  if (at === "bad" || turn === "bad" || size_ === "bad" || !tilt) return `In shot "${shot}", "${who}" needs \`at\` as [x,y,z] or keys [seconds,x,y,z], and \`turn\` and \`size\` as a number or keys [seconds,number], in order and within the shot (at most 24).`;
  let held = null;
  if (raw.on !== undefined) {
    const by = isObject(raw.on) ? line(raw.on.who, 64) : "";
    if (!cast.has(by) || by === who) return `In shot "${shot}", "${who}" is held by someone who is not in the cast.`;
    held = { who: by, part: line(raw.on.part, 64) };
  }
  if (raw.acts !== undefined && (!Array.isArray(raw.acts) || raw.acts.length > 16)) return `In shot "${shot}", "${who}" has more than 16 acts.`;
  const acts = [];
  for (const act of raw.acts ?? []) {
    const when = isObject(act) ? number(act.at ?? 0) : null;
    if (when === null || when < 0 || when > seconds || (acts.length && when < acts[acts.length - 1].at)) return `In shot "${shot}", "${who}" has an act without a time, or out of order.`;
    if (act.face !== undefined && !FACE_MOODS.includes(act.face)) return `In shot "${shot}", "${who}" has a face that is not one of ${FACE_MOODS.join(", ")}.`;
    const look = Array.isArray(act.look) && act.look.length === 2 ? act.look.map((n) => within(n, -1, 1, 0)) : null;
    acts.push({ at: when, play: act.play === undefined ? null : line(act.play, 64), speed: within(act.speed, 0, 4, 1), from: within(act.from, 0, 30, 0), face: act.face ?? null, look, shut: act.shut === true });
  }
  // How brightly its glowing parts shine: a lamp that goes out, a star that lights up again.
  const glow = moving(raw.glow, seconds, 1, 24, 0, 2);
  if (glow === "bad") return `In shot "${shot}", "${who}" has a \`glow\` that is not a number from 0 to 2 or keys of it.`;
  return { who, at: at ?? [[0, 0, 0, 0]], turn: turn ?? [[0, 0]], tilt, size: size_ ?? [[0, 1]], glow: glow ?? [[0, 1]], on: held, acts };
}

function film(data) {
  const sounds = soundEffects(data.sounds);
  if (!sounds.ok) return sounds;
  const song = music(data.music);
  if (!song.ok) return song;
  const heard = new Set(sounds.list.map((sound) => sound.id));
  const cast = idList(data.cast, MAX_CAST, "cast member", (raw, id) => {
    const widget = line(raw.widget ?? raw.id, 80);
    if (!ID.test(widget)) return `Cast member "${id}" needs \`widget\`: the \`widget_id\` of a 3D model card in this conversation.`;
    return { id, widget, name: line(raw.name, 40) || id, color: hex(raw.color), voice: raw.voice === undefined ? null : within(raw.voice, 60, 1200, 220) };
  });
  if (!cast.ok) return cast;
  const known = new Map(cast.list.map((member) => [member.id, member]));
  let total = 0;
  const shots = idList(data.shots, MAX_SHOTS, "shot", (raw, id) => {
    const seconds = size(raw.seconds, 0.3, 30);
    if (!seconds) return `Shot "${id}" needs its length in \`seconds\`, from 0.3 to 30.`;
    total += seconds;
    const set = raw.set === undefined || raw.set === null ? null : line(raw.set, 64);
    if (set !== null && !known.has(set)) return `Shot "${id}" is set in a place that is not in the cast: "${set}".`;
    if (raw.actors !== undefined && (!Array.isArray(raw.actors) || raw.actors.length > 8)) return `Shot "${id}" has more than 8 actors.`;
    const actors = [];
    for (const each of raw.actors ?? []) {
      const made = actor(each, seconds, known, id);
      if (typeof made === "string") return made;
      if (actors.some((other) => other.who === made.who)) return `Shot "${id}" has "${made.who}" twice. A second one needs a cast entry of its own.`;
      actors.push(made);
    }
    for (const each of actors) if (each.on && (!actors.some((other) => other.who === each.on.who) || actors.find((other) => other.who === each.on.who).on)) return `In shot "${id}", "${each.who}" is held by "${each.on.who}", who is not standing in it.`;
    const eye = isObject(raw.camera) ? raw.camera : {};
    const from = moving(eye.from, seconds, 3, 12), to = moving(eye.to, seconds, 3, 12), zoom = moving(eye.zoom, seconds, 1, 12, 5, 120), roll = moving(eye.roll, seconds, 1, 12, -180, 180);
    if (!from || !to || [from, to, zoom, roll].includes("bad")) return `Shot "${id}" needs a camera: \`from\` and \`to\` as [x,y,z] or keys [seconds,x,y,z], and optionally \`zoom\` (5 to 120 degrees) and \`roll\`.`;
    const light = moving(raw.light, seconds, 1, 24, 0, 4);
    if (light === "bad") return `Shot "${id}" has a \`light\` that is not a number from 0 to 4 or keys of it.`;
    const cues = (list, most, what, build) => {
      if (list === undefined) return [];
      if (!Array.isArray(list) || list.length > most) return `Shot "${id}" has more than ${most} ${what}.`;
      const out = [];
      for (const cue of list) {
        const at = isObject(cue) ? number(cue.at ?? 0) : null;
        if (at === null || at < 0 || at > seconds) return `Shot "${id}" has one of its ${what} outside the shot.`;
        const made = build(cue, at);
        if (typeof made === "string") return made;
        out.push(made);
      }
      return out;
    };
    const say = cues(raw.say, 8, "lines", (cue, at) => {
      const text = line(cue.text, 160), who = cue.who === undefined ? null : line(cue.who, 64);
      if (!text) return `Shot "${id}" has a line with no text.`;
      if (who !== null && !known.has(who)) return `Shot "${id}" has a line said by someone who is not in the cast: "${who}".`;
      return { at, seconds: Math.min(seconds - at, within(cue.seconds, 0.3, 30, Math.max(1.2, text.length / 15))), who, text, as: FILM_WORDS.includes(cue.as) ? cue.as : "subtitle", quiet: cue.quiet === true };
    });
    if (typeof say === "string") return say;
    const effects = cues(raw.effects, 8, "effects", (cue, at) => {
      if (!FILM_EFFECTS.includes(cue.kind)) return `Shot "${id}" has an effect that is not one of ${FILM_EFFECTS.join(", ")}.`;
      return { kind: cue.kind, at, seconds: Math.min(seconds - at, within(cue.seconds, 0.05, 30, seconds)), color: hex(cue.color), amount: within(cue.amount, 0, 1, 0.5), x: within(cue.x, -1, 2, 0.5), y: within(cue.y, -1, 2, 0.5), angle: within(cue.angle, -360, 360, 0) };
    });
    if (typeof effects === "string") return effects;
    const played = cues(raw.sounds, 16, "sounds", (cue, at) => {
      const sound = line(cue.sound, 64);
      return heard.has(sound) ? { at, sound, volume: within(cue.volume, 0, 2, 1) } : `Shot "${id}" plays a sound the film does not have: "${sound}".`;
    });
    if (typeof played === "string") return played;
    const cut = FILM_CUTS.includes(raw.cut) ? raw.cut : "cut";
    return {
      id, title: line(raw.title, 80) || id, seconds, set, scene: changedSurroundings(raw.scene), light: light ?? [[0, 1]], actors,
      camera: { from, to, zoom: zoom ?? [[0, 35]], roll: roll ?? [[0, 0]], shake: within(eye.shake, 0, 1, 0), ease: eye.ease !== false },
      cut, cutSeconds: Math.min(seconds, within(raw.cut_seconds, 0.05, 3, 0.5)), say, effects, sounds: played, note: line(raw.note, 240),
    };
  });
  if (!shots.ok) return shots;
  if (total > MAX_FILM_SECONDS) return bad(`A film lasts at most ${MAX_FILM_SECONDS} seconds; this one is ${Math.round(total)}.`);
  return {
    ok: true,
    data: {
      note: line(data.note, 240), style: STYLES.includes(data.style) ? data.style : "anime", sketch: data.sketch === true, twos: data.twos !== false, glow: within(data.glow, 0, 1, 0.35),
      seconds: total, cast: cast.list, shots: shots.list, sounds: sounds.list, music: song.music,
    },
  };
}

const filmText = (data) => [
  ...(data.note ? [data.note] : []),
  `${data.shots.length} shot${data.shots.length === 1 ? "" : "s"}, ${Math.round(data.seconds * 10) / 10} seconds. Cast: ${data.cast.map((member) => `${member.name} (${member.widget})`).join(", ")}`,
  ...data.shots.flatMap((shot, index) => [
    `${index + 1}. ${shot.title} (${shot.seconds} s)${shot.note ? `: ${shot.note}` : ""}`,
    ...shot.say.map((said) => `   ${said.who ? `${data.cast.find((member) => member.id === said.who).name}: ` : ""}${said.text}`),
  ]),
];

/**
 * The model cards a film is made of, as they are now in the conversation: each cast member's
 * checked data, or a sentence saying why it is not there. The sources are the index's own.
 */
export function filmCast(data, index) {
  return data.cast.map((member) => {
    const newest = index.latest.get(member.widget);
    const source = newest ? index.sources.get(`${member.widget}@${newest.version}`) : undefined;
    if (source === undefined) return { ...member, source: "", reason: index.broken?.has(member.widget) ? `The card \`${member.widget}\` did not pass its check: ${index.broken.get(member.widget)}` : `No card named \`${member.widget}\` is in this conversation yet.` };
    if (index.types?.get(member.widget) !== "model") return { ...member, source: "", reason: `\`${member.widget}\` is not a 3D model.` };
    return { ...member, source, reason: "" };
  });
}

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

// ---------------------------------------------------------------------------------------------
// A dashboard is a layout, not data: a grid whose cells name other cards of the same
// conversation by their `widget_id`. Each card is still written, checked, edited and answered as
// itself, so a `widget-edit` to one of them shows in the dashboard with nothing sent again.

export const DASHBOARD_HEIGHTS = ["auto", "short", "medium", "tall"];
const MAX_DASHBOARD_COLUMNS = 4;
const MAX_DASHBOARD_ITEMS = 12;
/** What a card is written with. An item that carries one of these is a card written inside the dashboard. */
const CARD_FIELDS = ["type", "data", "items", "title", "version", "lifecycle_state"];

/** `self` is the envelope the data arrived in, when there is one: a dashboard may not name itself. */
function dashboard(data, self = {}) {
  const columns = data.columns === undefined ? 2 : data.columns;
  if (!Number.isInteger(columns) || columns < 1 || columns > MAX_DASHBOARD_COLUMNS) return bad(`A dashboard has 1 to ${MAX_DASHBOARD_COLUMNS} columns.`);
  if (!Array.isArray(data.items) || !data.items.length) return bad('A dashboard needs at least one item, each naming a card: {"widget":"its-widget_id"}.');
  if (data.items.length > MAX_DASHBOARD_ITEMS) return bad(`A dashboard holds at most ${MAX_DASHBOARD_ITEMS} cards.`);
  const seen = new Set();
  const items = [];
  for (const entry of data.items) {
    // The id alone is enough for a cell that is one column wide and as tall as its card.
    const raw = typeof entry === "string" ? { widget: entry } : entry;
    if (!isObject(raw)) return bad('Each dashboard item must name a card: {"widget":"its-widget_id"}.');
    if (CARD_FIELDS.some((field) => Object.hasOwn(raw, field))) {
      return bad("A dashboard item names a card by its `widget_id` and holds none of its own, so a dashboard cannot hold a dashboard: post each card by itself, then arrange them.");
    }
    const widget = line(raw.widget, 80);
    if (!ID.test(widget)) return bad("Each dashboard item needs `widget`: the `widget_id` of a card in this conversation.");
    if (widget === self.id) return bad("A dashboard cannot hold itself.");
    if (seen.has(widget)) return bad(`A dashboard shows each card once: "${widget}" is named twice.`);
    seen.add(widget);
    const span = raw.span === undefined ? 1 : raw.span;
    if (!Number.isInteger(span) || span < 1 || span > columns) return bad(`"${widget}" has a span outside 1 to ${columns}, the dashboard's columns.`);
    const height = raw.height === undefined ? "auto" : raw.height;
    if (!DASHBOARD_HEIGHTS.includes(height)) return bad(`"${widget}" has a height that is not one of ${DASHBOARD_HEIGHTS.join(", ")}.`);
    items.push({ widget, span, height });
  }
  return { ok: true, data: { columns, items, note: line(data.note, 240) } };
}
const dashboardText = (data) => [
  ...(data.note ? [data.note] : []),
  `${data.columns} column${data.columns === 1 ? "" : "s"} of cards: ${data.items.map((item) => `${item.widget}${item.span > 1 ? ` (${item.span} wide)` : ""}`).join(", ")}`,
];

/**
 * What each type is. `actions` are the only events a widget of that type may send; an action
 * marked `once` answers the widget, so no second answer is taken for the same version.
 */
const cel = celChecks({ isObject, line, number, within, hex, bad, ID, idList, soundEffects, music, effects: FILM_EFFECTS });

export const CORE_WIDGET_TYPES = {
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
  dashboard: { label: "Dashboard", check: dashboard, text: dashboardText, actions: {} },
  film: { label: "Film", check: film, text: filmText, actions: {} },
  drawings: { label: "Drawings", check: cel.drawings, text: cel.drawingsText, actions: {} },
  anime: { label: "Anime", check: cel.anime, text: cel.animeText, actions: {} },
};
/** The nineteen every AI is told of, and the kinds that features bring (cards/index.mjs). */
export const WIDGET_TYPES = {
  ...CORE_WIDGET_TYPES,
  ...extraWidgetTypes({ isObject, line, block, number, bad, ID, idList, cell, names, hex, within }, CORE_WIDGET_TYPES),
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
  try { checked = WIDGET_TYPES[type].check(raw.data, { id }); } catch { checked = bad("The widget's data could not be read."); }
  if (!checked.ok) return checked;
  return { ok: true, widget: { ...widget, data: checked.data } };
}

// ---------------------------------------------------------------------------------------------
// Editing a widget without writing it out again.
//
// A large widget (a 3D model is tens of thousands of characters) used to be sent whole to change
// one colour. An edit names the widget, gives the next version and says only what is different:
//
//   { "widget_id": "trex", "version": 7,
//     "remove": ["data.parts[id=horn]"],
//     "set": { "title": "T. rex, green", "data.parts[id=tail].color": "#5d7a3a", "data.parts[+]": { ... } } }
//
// The edit is applied to the newest earlier version of that widget, and the result is then a
// widget like any other: it goes through `parseWidget` whole, so an edit can do nothing a widget
// written out could not.

const MAX_EDIT_OPS = 64;
/** What an edit may reach. A widget's id and type are what it is, and are never edited. */
const EDIT_ROOTS = new Set(["title", "lifecycle_state", "theme_override", "source_run_id", "data"]);
const EDIT_KEY = /^[A-Za-z_][A-Za-z0-9_]{0,63}/;
const EDIT_STEP = /^\[(\+|\d{1,6}|id=[A-Za-z0-9][A-Za-z0-9._:-]{0,79})\]/;
/** Names that reach an object's own machinery instead of its data. */
const NOT_A_KEY = new Set(["__proto__", "prototype", "constructor"]);

/** `data.parts[id=tail].color` as its steps: keys, places in a list, list items by their `id`. */
function editPath(path) {
  if (typeof path !== "string" || path.length > 400) return null;
  const steps = [];
  let rest = path;
  while (rest) {
    const key = EDIT_KEY.exec(rest)?.[0];
    if (!key || NOT_A_KEY.has(key)) return null;
    steps.push({ key });
    rest = rest.slice(key.length);
    for (let found = EDIT_STEP.exec(rest); found; found = EDIT_STEP.exec(rest)) {
      const inner = found[1];
      steps.push(inner === "+" ? { append: true } : inner.startsWith("id=") ? { id: inner.slice(3) } : { index: Number(inner) });
      rest = rest.slice(found[0].length);
    }
    if (!rest) break;
    if (rest[0] !== "." || rest.length === 1) return null;
    rest = rest.slice(1);
  }
  if (!steps.length || steps.length > 16 || !EDIT_ROOTS.has(steps[0].key)) return null;
  // "Add to the end" only makes sense as the last step.
  return steps.slice(0, -1).some((step) => step.append) ? null : steps;
}

/** Where one step leads from `holder`, or `undefined` when there is nothing there. */
function editStep(holder, step) {
  if (step.key !== undefined) return isObject(holder) && Object.hasOwn(holder, step.key) ? holder[step.key] : undefined;
  if (!Array.isArray(holder)) return undefined;
  if (step.index !== undefined) return holder[step.index];
  if (step.id !== undefined) return holder.find((item) => isObject(item) && String(item.id) === step.id);
  return undefined;
}

function editOne(raw, path, change) {
  const steps = editPath(path);
  if (!steps) return `\`${String(path).slice(0, 80)}\` is not a path this edit may use.`;
  let holder = raw;
  for (const step of steps.slice(0, -1)) {
    holder = editStep(holder, step);
    if (holder === undefined || holder === null || typeof holder !== "object") return `\`${path}\` leads nowhere in the earlier version.`;
  }
  const last = steps[steps.length - 1];
  const missing = `\`${path}\` is not in the earlier version.`;
  if (last.key !== undefined) {
    if (!isObject(holder)) return missing;
    if (change.remove) {
      if (!Object.hasOwn(holder, last.key)) return missing;
      // The widget's own top-level fields are part of every widget and cannot be taken away.
      if (holder === raw) return `\`${path}\` cannot be removed.`;
      delete holder[last.key];
    } else {
      holder[last.key] = change.value;
    }
    return "";
  }
  if (!Array.isArray(holder)) return missing;
  if (last.append) {
    if (change.remove) return `\`${path}\` cannot be removed.`;
    holder.push(change.value);
    return "";
  }
  const at = last.index !== undefined ? last.index : holder.findIndex((item) => isObject(item) && String(item.id) === last.id);
  if (at < 0 || at >= holder.length) return missing;
  if (change.remove) holder.splice(at, 1);
  else holder[at] = change.value;
  return "";
}

/** Reads an edit far enough to know which widget and version it makes. */
export function readWidgetEdit(source) {
  if (typeof source !== "string" || !source.trim()) return bad("The edit is empty.");
  if (new TextEncoder().encode(source).byteLength > MAX_WIDGET_BYTES) return bad("The edit is larger than 128 KiB.");
  let raw;
  try { raw = JSON.parse(source); } catch { return bad("The edit is not one valid JSON object."); }
  if (!isObject(raw)) return bad("The edit is not one JSON object.");
  const id = line(raw.widget_id, 80);
  if (!ID.test(id)) return bad("`widget_id` must name the widget this edit changes.");
  if (!Number.isInteger(raw.version) || raw.version < 2 || raw.version > 1_000_000) return bad("`version` must be the next whole number after the version being changed.");
  const remove = raw.remove ?? [];
  const set = raw.set ?? {};
  if (!Array.isArray(remove) || !isObject(set)) return bad("`remove` must be a list of paths and `set` an object of paths and values.");
  const count = remove.length + Object.keys(set).length;
  if (!count) return bad("The edit changes nothing: give `set`, `remove` or both.");
  if (count > MAX_EDIT_OPS) return bad(`An edit may make at most ${MAX_EDIT_OPS} changes. Write the widget out again for more.`);
  return { ok: true, edit: { id, version: raw.version, remove, set } };
}

/**
 * Applies an edit to the source of the version before it. Returns the source of the new
 * version, which is then read by `parseWidget` like a widget that was written out.
 */
export function applyWidgetEdit(baseSource, editSource) {
  const read = readWidgetEdit(editSource);
  if (!read.ok) return read;
  const { edit } = read;
  let raw;
  try { raw = JSON.parse(baseSource); } catch { raw = null; }
  if (!isObject(raw) || line(raw.widget_id, 80) !== edit.id) return bad("The version this edit changes could not be read.");
  if (!Number.isInteger(raw.version) || raw.version >= edit.version) return bad(`This edit makes version ${edit.version}, which is not newer than the one it changes.`);
  // Removals first, in the order written, so "take this out and add that" reads naturally.
  for (const path of edit.remove) {
    const failed = editOne(raw, path, { remove: true });
    if (failed) return bad(failed);
  }
  for (const [path, value] of Object.entries(edit.set)) {
    const failed = editOne(raw, path, { value });
    if (failed) return bad(failed);
  }
  raw.version = edit.version;
  const source = JSON.stringify(raw);
  if (new TextEncoder().encode(source).byteLength > MAX_WIDGET_BYTES) return bad("The edited widget is larger than 128 KiB.");
  return { ok: true, source, id: edit.id, version: edit.version };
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
/**
 * The one action every card takes: asking, in your own words, for it to be changed. Any AI you
 * address may answer by posting the card again with a higher version, so a card (a model, a
 * world, a board) is something you and the council work on together.
 */
export const CHANGE_ACTION = "request_change";

export class WidgetReplyError extends Error {}

/** Exact source as displayed, including the message that supplied it. */
export function currentWidget(index, widget) {
  const latest = index.latest.get(widget.id);
  return !!widget.origin?.eventId && latest?.eventId === widget.origin.eventId && latest.version === widget.version
    && index.sources.get(`${widget.id}@${widget.version}`)?.trim() === widget.origin.source.trim();
}

export function actionEvent(widget, action, payload = {}) {
  if (!isObject(payload)) return null;
  if (action === CHANGE_ACTION) {
    const text = block(payload.text, 2000).trim();
    if (!text) return null;
    payload = { text };
  } else if (!Object.hasOwn(WIDGET_TYPES[widget.type]?.actions ?? {}, action)) return null;
  const body = stable(payload);
  if (body.length > 4000) return null;
  return { widget_id: widget.id, version: widget.version, action, payload: JSON.parse(body), key: `${widget.id}@${widget.version}:${action}:${body}` };
}

/** The one line an action is delivered as. */
export function actionLine(event) {
  // The native mention scanner sees the entire line, even JSON strings. A typed
  // @all in a form must round-trip as data without becoming another addressee.
  const body = stable({ widget_id: event.widget_id, version: event.version, action: event.action, payload: event.payload }).replaceAll("@", "\\u0040");
  return `${ACTION_PREFIX} ${event.recipient ? body.slice(0, -1) + ',"recipient":' + stable(event.recipient) + "}" : body}`;
}

/** Reads an action line back, or null when the line is not one. */
export function readActionLine(text) {
  const at = typeof text === "string" ? text.indexOf(ACTION_PREFIX) : -1;
  if (at < 0) return null;
  let raw;
  try { raw = JSON.parse(text.slice(at + ACTION_PREFIX.length).split("\n")[0]); } catch { return null; }
  if (!isObject(raw) || !ID.test(line(raw.widget_id, 80)) || !Number.isInteger(raw.version) || typeof raw.action !== "string") return null;
  if ("recipient" in raw && (!isObject(raw.recipient) || !["agent", "event", "node", "handle"].every(k => typeof raw.recipient[k] === "string"))) return null;
  const payload = isObject(raw.payload) ? raw.payload : {};
  return { widget_id: raw.widget_id, version: raw.version, action: raw.action, payload, ...(raw.recipient && { recipient: raw.recipient }), key: `${raw.widget_id}@${raw.version}:${raw.action}:${stable(payload)}` };
}

export function closedFences(text) {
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
  // The whole source of each version, written out or made by an edit, and why an edit failed.
  const sources = new Map();
  const failed = new Map();
  // The type of each widget's newest version, and why a widget that was written out and has no
  // good version could not be drawn. A dashboard reads both to decide what a cell shows.
  const types = new Map();
  const broken = new Map();
  for (const event of events.slice(-NEWEST_EVENTS)) {
    if (event.kind !== "message" || typeof event.text !== "string") continue;
    if (event.sender === "human") {
      // A click is sent as a message of its own. What a command printed is sent as the person's
      // too, and people quote; neither is an answer, so the line must be the whole message.
      const text = event.text.trim();
      if (!text.startsWith(ACTION_PREFIX) || text.includes("\n")) continue;
      const action = readActionLine(text);
      if (!action) continue;
      const key = `${action.widget_id}@${action.version}`;
      if (action.recipient) {
        const owner = latest.get(action.widget_id);
        if (!owner || owner.version !== action.version || owner.sender !== action.recipient.agent) continue;
        // The same message has a different local ID on each linked computer.
        const source = owner.sourceEvent?.split("/")[1] ?? owner.eventId;
        if (source !== action.recipient.event) continue;
      }
      sent.set(key, [...(sent.get(key) ?? []), { ...action, at: event.ts }]);
      continue;
    }
    if (!event.text.includes("```")) continue;
    for (const drawn of widgetsIn(event)) {
      if (drawn.broken) {
        broken.set(drawn.id, drawn.broken);
        continue;
      }
      let made = drawn;
      if (drawn.edit) {
        made = editedWidget(event, drawn, latest, sources);
        if (!made.ok) {
          failed.set(editKey(event.id, drawn.id, drawn.version), made.error);
          continue;
        }
        sources.set(`${made.id}@${made.version}`, made.source);
        sources.set(editKey(event.id, made.id, made.version), made.source);
      } else {
        sources.set(`${drawn.id}@${drawn.version}`, drawn.source);
      }
      const known = latest.get(made.id);
      if (!known || made.version >= known.version) {
        // Another message reusing a version starts unanswered, even for older,
        // unaddressed action lines saved before recipient metadata was added.
        if (known?.version === made.version && known.eventId !== event.id) sent.delete(`${made.id}@${made.version}`);
        latest.set(made.id, { version: made.version, sender: event.sender, eventId: event.id,
          ...(event.conversation && { conversation: event.conversation }),
          ...(event.via != null && { via: event.via }),
          ...(event.source_event != null && { sourceEvent: event.source_event }) });
        types.set(made.id, made.type);
      }
      broken.delete(made.id);
    }
  }
  return { latest, sent, sources, failed, types, broken };
}

/** Where the index keeps what one edit in one message made, or why it could not be made. */
export const editKey = (eventId, widgetId, version) => `${eventId}:${widgetId}@${version}`;

/**
 * The cards one message draws, read once. The index is rebuilt for every event that arrives, and
 * checking a large card again each time cost milliseconds per event in a conversation with many.
 * A message is never changed after it is written, so what it draws is kept beside it, for as
 * long as the message itself is.
 */
const DRAWN = new WeakMap();
function widgetsIn(event) {
  const kept = DRAWN.get(event);
  if (kept && kept.text === event.text) return kept.drawn;
  const drawn = [];
  for (const [fence, found] of closedFences(event.text).entries()) {
    if (isWidgetEditLanguage(found.lang)) {
      const read = readWidgetEdit(found.code);
      drawn.push(read.ok ? { edit: true, fence, id: read.edit.id, version: read.edit.version, source: found.code }
        : { edit: true, fence, id: "", version: 0, source: found.code, error: read.error });
      continue;
    }
    if (!isWidgetLanguage(found.lang)) continue;
    const parsed = parseWidget(found.code);
    if (parsed.ok) {
      drawn.push({ fence, id: parsed.widget.id, version: parsed.widget.version, type: parsed.widget.type, source: found.code });
    } else {
      // It makes no version. Its id is kept when it can be read, so a dashboard that names it can say why its cell is empty.
      const id = refusedId(found.code);
      if (id) drawn.push({ fence, id, version: 0, broken: parsed.error });
    }
  }
  DRAWN.set(event, { text: event.text, drawn });
  return drawn;
}

/** The id a widget that failed its check was written under, when that much of it can be read. */
function refusedId(source) {
  if (source.length > MAX_WIDGET_BYTES) return "";
  let raw;
  try { raw = JSON.parse(source); } catch { return ""; }
  const id = isObject(raw) ? line(raw.widget_id, 80) : "";
  return ID.test(id) ? id : "";
}

/**
 * The widget an edit makes: the newest earlier version of the one it names, changed, and then
 * checked whole. Kept beside the message for as long as the version it changed is the same text.
 */
const EDITED = new WeakMap();
function editedWidget(event, drawn, latest, sources) {
  if (drawn.error) return bad(drawn.error);
  const before = latest.get(drawn.id);
  const base = before ? sources.get(`${drawn.id}@${before.version}`) : undefined;
  if (base === undefined) return bad(`This edit changes \`${drawn.id}\`, which is not in the newest messages of this conversation. Write the widget out whole.`);
  const kept = EDITED.get(event)?.get(drawn.fence);
  if (kept && kept.base === base) return kept.made;
  let made = applyWidgetEdit(base, drawn.source);
  if (made.ok) {
    const parsed = parseWidget(made.source);
    made = parsed.ok ? { ...made, type: parsed.widget.type } : bad(`After this edit the widget is not valid: ${parsed.error}`);
  }
  if (!EDITED.has(event)) EDITED.set(event, new Map());
  EDITED.get(event).set(drawn.fence, { base, made });
  return made;
}

/**
 * What each cell of a dashboard shows now: the newest version of the card it names, read from
 * the conversation's index, or a sentence saying why there is nothing to draw. The sources are
 * the index's own strings, so a card is not checked again for being in a dashboard.
 *
 * A cell's `state` is `card` (with the card's `type`, `version`, `sender` and `source`),
 * `missing` (no such card in the newest messages), `failed` (it was written and did not pass its
 * check) or `nested` (it is a dashboard, which is never drawn inside another).
 */
export function dashboardCells(data, index) {
  return data.items.map((item) => {
    const empty = (state, reason) => ({ ...item, state, reason });
    const newest = index.latest.get(item.widget);
    const source = newest ? index.sources.get(`${item.widget}@${newest.version}`) : undefined;
    if (source === undefined) {
      const why = index.broken?.get(item.widget);
      return why ? empty("failed", `The card \`${item.widget}\` did not pass its check: ${why}`) : empty("missing", `No card named \`${item.widget}\` is in this conversation yet.`);
    }
    const type = index.types?.get(item.widget);
    if (type === "dashboard") return empty("nested", `\`${item.widget}\` is a dashboard, and a dashboard does not hold another.`);
    return { ...item, state: "card", type, version: newest.version, sender: newest.sender, source };
  });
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
export function createActionRouter({ index, deliver, pending = new Set() }) {
  return {
    async dispatch(widget, action, payload) {
      const event = actionEvent(widget, action, payload);
      if (!event) return { ok: false, reason: "unknown-action" };
      if (widget.state !== "ready" && widget.state !== "partial") return { ok: false, reason: "not-ready" };
      const current = index();
      const { latest, sent } = current;
      if (widget.origin && !currentWidget(current, widget)) return { ok: false, reason: "superseded" };
      if ((latest.get(widget.id)?.version ?? widget.version) > widget.version) return { ok: false, reason: "superseded" };
      const earlier = sent.get(`${widget.id}@${widget.version}`) ?? [];
      const owner = latest.get(widget.id);
      const scope = JSON.stringify([owner?.conversation, owner?.eventId, owner?.sender, owner?.sourceEvent]);
      const key = scope + event.key;
      if (earlier.some((taken) => taken.key === event.key) || pending.has(key)) return { ok: true, repeated: true };
      const once = (name) => WIDGET_TYPES[widget.type].actions[name]?.once;
      const answering = `${scope}:${widget.id}@${widget.version}:answer`;
      if (once(action) && (earlier.some((taken) => once(taken.action)) || pending.has(answering))) return { ok: false, reason: "answered" };
      pending.add(key);
      if (once(action)) pending.add(answering);
      try {
        await deliver(event, widget);
        return { ok: true };
      } catch (error) {
        pending.delete(key);
        if (once(action)) pending.delete(answering);
        if (error === "The AI that posted this card is unavailable. No reply was sent.") return { ok: false, reason: "missing-author" };
        return { ok: false, reason: error instanceof WidgetReplyError ? error.message : "failed" };
      }
    },
  };
}
