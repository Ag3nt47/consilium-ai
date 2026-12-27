// A Consilium card as an Aurelia scene: one card is one window on the HUD.
//
// Aurelia owns this translation. It is `scene_from_card` in Aurelia's `aurelia/spatial/cards.py`,
// and the tables in its `wire/scene/v1/README.md` ("Consilium's cards") are the whole of it. This
// file is the same few lines in JavaScript, so a card the person asks to see on the HUD can be
// sent from here. It must say exactly what the Python says: `tests/card-scene.test.mjs` holds it
// to what Aurelia's own code makes of 32 real cards (`scripts/aurelia-card-scenes.mjs` writes
// those down). When Aurelia changes the translation, change it here to match, never the other way.
//
//     card (what parseWidget returns)   scene
//     id                                windows[0].id
//     version                           windows[0].version      (comes back in USER_ACTION)
//     title                             windows[0].title
//     type                              windows[0].component    ("timeline" is "schedule", "map" is "map_pin")
//     data                              windows[0].payload      (four fields renamed; a chart's series regrouped)
//     state                             ready, partial: severity "info"; stale: "neutral";
//                                       loading, error: no window, one line of hypothesis
//     run                               briefing.sources[0].label
//     theme                             not carried: the HUD draws every window from its own theme
//
// Consilium draws nothing of this. It sends what the card means; Aurelia decides how it looks.
// What the person answers on the HUD comes back as the card's own action (`cardAnswer` below),
// and goes out by the path a click on the card in the chat takes.

import { fromWire, parseScene, readUserAction, MAX_STORYLINE_ID } from "./scene.mjs";

/** The component that holds each kind of card. */
export const COMPONENT_OF = {
  chart: "chart", table: "table", stats: "stats", steps: "steps", kanban: "kanban", tree: "tree",
  matrix: "matrix", poll: "poll", form: "form", diff: "diff", approval: "approval",
  // Aurelia already had a `timeline` (events down a rail), so Consilium's dated plan is a `schedule`.
  timeline: "schedule",
  // One place on a map is one pin.
  map: "map_pin",
};

/** Kinds of card that have no component, and why, in Aurelia's words. */
export const NOT_CARRIED = {
  diagram: "A diagram card is Mermaid source, and the HUD has no web engine to draw Mermaid with.",
  model: "A 3D model card is not carried yet: the HUD has no view for one.",
  film: "A film card is made of 3D model cards, and the HUD has no view for one.",
  drawings: "A card of drawings is artwork, and the HUD has no view for one.",
  anime: "A hand-drawn film is played from cards of drawings, and the HUD has no view for one.",
  dashboard: "A dashboard arranges other cards and holds no data of its own: show each of its cards on the HUD by itself.",
};

// The checker hands back four fields under another name than the one they are written with.
const RENAMED = {
  chart: { xLabel: "x_label", yLabel: "y_label" },
  approval: { blastRadius: "blast_radius" },
  form: { submit: "submit_label" },
};

// How much an approval asks for, as the window's severity.
const SEVERITY_OF_RISK = { low: "info", medium: "warning", high: "critical" };

const isObject = (value) => Boolean(value) && typeof value === "object" && !Array.isArray(value);
const bad = (error) => ({ ok: false, error });

/** The checker turns every series into `{x, y}` points; a payload keeps them as they are written. */
function chartPayload(data) {
  const { series, ...payload } = data;
  const byCategory = data.categories !== null && data.categories !== undefined;
  payload.series = series.map((one) => (byCategory
    ? { name: one.name, values: one.points.map((point) => point.y) }
    : { name: one.name, points: one.points.map((point) => [point.x, point.y]) }));
  return payload;
}

/** A card's `data` as the payload of its component. */
function payloadFromCard(kind, data, title) {
  // `zoom` has no counterpart: map_pin loads no tiles and frames its pins by itself.
  if (kind === "map") return { pins: [{ id: "place", label: data.label || title, lat: data.latitude, lon: data.longitude }] };
  const renamed = RENAMED[kind] ?? {};
  return Object.fromEntries(Object.entries(kind === "chart" ? chartPayload(data) : data).map(([key, value]) => [Object.hasOwn(renamed, key) ? renamed[key] : key, value]));
}

/**
 * The SCENE_SPAWN that shows one card, named `storylineId` as the conversation names it (the
 * conversation's mark is put in front on the way out, `toWire` in scene.mjs).
 *
 * `card` is what `parseWidget` returns as `widget`. Answers `{ ok: true, scene }`, or
 * `{ ok: false, error }` with a sentence saying why: a kind of card that is not carried, one that
 * is not a card at all, or a scene Aurelia's contract refuses the shape of (it is stricter than
 * Consilium in a few places: a number beyond ±1e18, a day that is not on the calendar).
 *
 * A card that is loading or that failed has nothing to draw: its scene has no window, only one
 * line of hypothesis. `cardWindow` says whether a card has a window to show.
 */
export function sceneFromCard(card, { storylineId }) {
  if (!isObject(card)) return bad("A card is one JSON object.");
  const { type: kind, title, state } = card;
  if (Object.hasOwn(NOT_CARRIED, kind)) return bad(NOT_CARRIED[kind]);
  if (!Object.hasOwn(COMPONENT_OF, kind)) return bad(`"${kind}" is not a kind of card the HUD knows.`);
  if (typeof title !== "string" || !title || typeof card.id !== "string") return bad("A card needs an id and a title.");
  const scene = { type: "SCENE_SPAWN", storyline_id: storylineId };
  const data = card.data;
  if (state === "loading" || state === "error" || !isObject(data)) {
    // Nothing to draw yet, or the card says it failed: one line, as a storyline that is still a
    // hypothesis is shown. A window that is already open stays as it was.
    let line;
    if (state === "error") line = `${title}: ${card.message || "the card reported that it failed."}`;
    else if (state === "loading") {
      scene.phase = "TRIAGE";
      line = `${title}: loading.`;
    } else return bad("A card that is ready needs its data.");
    // Cut by characters, as Aurelia cuts it, so a symbol outside the basic plane is never halved.
    scene.hypothesis = [...line].slice(0, 240).join("");
  } else {
    let payload;
    try { payload = payloadFromCard(kind, data, title); } catch { return bad(`The ${kind} card is not in the shape Consilium's checker emits.`); }
    const severity = state === "stale" ? "neutral" : kind === "approval" ? SEVERITY_OF_RISK[data.risk] ?? "info" : "info";
    const window = { id: card.id, component: COMPONENT_OF[kind], title, severity };
    if (Number.isInteger(card.version)) window.version = card.version;
    window.payload = payload;
    // The person put this card there to look at: it stays until they close it.
    scene.ttl_seconds = null;
    scene.windows = [window];
  }
  if (card.run) scene.briefing = { sources: [{ label: card.run }] };
  // Aurelia checks the scene again when it arrives, and then also what a schema cannot state.
  const checked = parseScene(JSON.stringify(scene));
  return checked.ok ? { ok: true, scene } : bad(checked.error);
}

/**
 * Whether a card has a window to put on the HUD. `{ ok: true }`, or `{ ok: false, reason }`: its
 * kind is not carried, or it is still loading or reported a failure and so has nothing to draw.
 */
export function cardWindow(card) {
  if (!isObject(card)) return { ok: false, reason: "A card is one JSON object." };
  if (Object.hasOwn(NOT_CARRIED, card.type)) return { ok: false, reason: NOT_CARRIED[card.type] };
  if (!Object.hasOwn(COMPONENT_OF, card.type)) return { ok: false, reason: `"${card.type}" is not a kind of card the HUD knows.` };
  if (card.state === "loading") return { ok: false, reason: "A card that is still loading has nothing to show yet." };
  if (card.state === "error" || !isObject(card.data)) return { ok: false, reason: "A card that reported a failure has nothing to show." };
  return { ok: true };
}

// ---------------------------------------------------------------------------------------------
// A card's storyline. One card is one storyline of one window, named for the card, so a newer
// version sent under the same name updates the window where it stands.

const CARD_PREFIX = "card.";

/**
 * The storyline a card is shown as, inside its conversation. A card's id may be 64 characters
 * and a storyline's name 48 here (scene.mjs puts the conversation's mark in front), so a long id
 * is cut and given a short fingerprint of the whole, which keeps two long ids apart.
 */
export function cardStoryline(cardId) {
  const id = String(cardId);
  if (CARD_PREFIX.length + id.length <= MAX_STORYLINE_ID) return `${CARD_PREFIX}${id}`;
  let hash = 0x811c9dc5;
  for (const unit of new TextEncoder().encode(id)) hash = Math.imul(hash ^ unit, 0x01000193);
  const print = (hash >>> 0).toString(16).padStart(8, "0");
  return `${CARD_PREFIX}${id.slice(0, MAX_STORYLINE_ID - CARD_PREFIX.length - print.length - 1)}.${print}`;
}

// ---------------------------------------------------------------------------------------------
// What the person answered on the HUD, as the card's own action.
//
// Aurelia reports an answer as USER_ACTION: poll `vote` {options}, form `submit` {values}, diff
// `apply_changes` {accepted, rejected}, approval `approve_once` | `approve_session` | `reject`
// with no payload. Those are the names and shapes the card in the chat sends, so what is read
// here goes to the same router (`createActionRouter` in genui.mjs) and leaves as the same
// `WIDGET-ACTION:` line. The router keeps its rules: an answer for a version that has been
// replaced, or for a card already answered, is refused there exactly as a click in the chat is.
//
// This step only makes sure the report is one the card in the chat could itself have sent.
// Anything else is refused whole; nothing is trimmed into shape.

const idList = (value, most) => Array.isArray(value) && value.length <= most && value.every((id) => typeof id === "string") && new Set(value).size === value.length;
const refused = (reason) => ({ ok: false, reason });
const READ = {
  // The options picked: at least one, each one of the card's, and only one unless the vote allows more.
  vote(data, payload) {
    const known = data.options.map((option) => option.id);
    const picked = payload?.options;
    if (!payload || Object.keys(payload).length !== 1 || !idList(picked, known.length) || !picked.length || picked.some((id) => !known.includes(id))) return null;
    // Said in the card's own order, whichever order they were picked in.
    return !data.multiple && picked.length > 1 ? null : { options: known.filter((id) => picked.includes(id)) };
  },
  // A value for every field and for nothing else, each of its field's kind and within the
  // length the form in the chat allows, with every required field filled. A form cannot hold a
  // field that asks for a secret (parseWidget refuses the card), and no other name is taken.
  submit(data, payload) {
    const values = payload?.values;
    if (!payload || Object.keys(payload).length !== 1 || !isObject(values) || Object.keys(values).length !== data.fields.length) return null;
    const out = {};
    for (const field of data.fields) {
      if (!Object.hasOwn(values, field.id)) return null;
      const value = values[field.id];
      const fits = field.kind === "checkbox" ? typeof value === "boolean"
        : field.kind === "number" ? value === "" || (typeof value === "number" && Number.isFinite(value))
        : field.kind === "select" ? field.options.includes(value)
        : field.kind === "textarea" ? typeof value === "string" && value.length <= 2000
        : typeof value === "string" && value.length <= 300 && !/[\r\n]/.test(value);
      if (!fits || (field.required && (value === "" || value === false))) return null;
      out[field.id] = value;
    }
    return { values: out };
  },
  // Every change decided, each one once.
  apply_changes(data, payload) {
    const known = data.changes.map((change) => change.id);
    if (!payload || Object.keys(payload).length !== 2 || !idList(payload.accepted, known.length) || !idList(payload.rejected, known.length)) return null;
    const decided = [...payload.accepted, ...payload.rejected];
    if (decided.length !== known.length || new Set(decided).size !== known.length || decided.some((id) => !known.includes(id))) return null;
    return { accepted: known.filter((id) => payload.accepted.includes(id)), rejected: known.filter((id) => payload.rejected.includes(id)) };
  },
};
// An approval's answer is its name and nothing more. It approves and runs nothing: it is the
// person's reply to the AI that asked, as it is in the chat.
const BARE = (_data, payload) => (payload === null ? {} : null);
const ANSWERS = {
  poll: { vote: READ.vote },
  form: { submit: READ.submit },
  diff: { apply_changes: READ.apply_changes },
  approval: { approve_once: BARE, approve_session: BARE, reject: BARE },
};

/**
 * Reads Aurelia's USER_ACTION for a card that Consilium put on the HUD.
 *
 * `card` is the card as it was sent (what `parseWidget` returns), `storylineId` the storyline it
 * was sent under and `conversation` the conversation it belongs to. Answers
 * `{ ok: true, action, payload }`, ready for the card's own router, or `{ ok: false, reason }`:
 *
 * - the message is not a USER_ACTION within the contract's bounds (`readUserAction`);
 * - it is for another conversation, storyline or window, or carries no version or another
 *   version than this card's;
 * - the action is not one this kind of card answers with on the HUD;
 * - the payload is not what the card in the chat could have sent for it.
 */
export function cardAnswer(message, { conversation, storylineId, card }) {
  const read = readUserAction(message);
  if (!read) return refused("The answer is not one Aurelia's contract allows.");
  if (fromWire(read.storyline_id, conversation) !== storylineId || read.source_window !== card.id) return refused("The answer is for another card.");
  if (read.version !== card.version) return refused("The answer does not say which version of the card it is for, or names another.");
  const reader = Object.hasOwn(ANSWERS, card.type) && Object.hasOwn(ANSWERS[card.type], read.action_id) ? ANSWERS[card.type][read.action_id] : null;
  if (!reader || !isObject(card.data)) return refused("This kind of card does not send that from the HUD.");
  const payload = reader(card.data, read.payload);
  return payload ? { ok: true, action: read.action_id, payload } : refused("The answer does not fit the card it is for.");
}
