// Aurelia storyline scenes, from Consilium's side.
//
// A scene is a set of linked windows that the Aurelia HUD opens beside what you are looking at
// and tells you in order. Aurelia owns all of it: the contract (Scene v1), the bus the messages
// travel on, the windows, the leader lines and the briefing. Consilium is the brains that
// decides what the story is. So this module does only three things, and draws nothing:
//
//   1. checks that a `scene` fence an AI wrote is a Scene v1 message, against Aurelia's own
//      schema (aurelia-scene-schema.mjs, copied unchanged);
//   2. hands it to Aurelia (aurelia-link.mjs) and keeps track of which conversation and which
//      AI each storyline belongs to;
//   3. says what a scene holds in plain words, for the chat chip and for when Aurelia is not
//      running.
//
//     ```scene
//     {"type":"SCENE_SPAWN","storyline_id":"deploy-4411","title":"Latency spike",
//      "windows":[{"id":"metric","component":"chart_diff","title":"Latency","payload":{...}}],
//      "links":[...]}
//     ```
//
// Consilium's own cards (a `widget` fence, genui.mjs) are a separate thing and stay in the chat.
// A scene is never drawn as a widget here, so the two cannot drift into two versions of one
// feature. What a person clicks in Aurelia comes back as one `SCENE-ACTION:` line to the AI
// that sent the scene. That line reports a choice. It approves and runs nothing.

import SCHEMA from "./aurelia-scene-schema.mjs";
import { closedFences } from "./genui.mjs";
import { orderConversationEvents } from "./conversation-events.mjs";
import { replyRecipient } from "./widget-reply.mjs";

export const SCENE_PROTOCOL = "aurelia.scene/1";
export const SCENE_LANGUAGES = new Set(["scene", "aurelia-scene"]);
export const SCENE_ACTION_PREFIX = "SCENE-ACTION:";
export const MAX_SCENE_BYTES = 4 * 1024 * 1024;
/** One fence may carry a few messages, for example a spawn and the focus that goes with it. */
export const MAX_MESSAGES = 8;
/** Aurelia allows 64. Consilium puts a 10-character conversation mark in front. */
export const MAX_STORYLINE_ID = 48;
export const CARD_PREFIX = "card.";
/** A scene is sent to Aurelia by itself only while its message is this new. */
export const FRESH_MS = 90_000;
const NEWEST_EVENTS = 400;
const PROVIDER_SENDS = ["SCENE_SPAWN", "SYNC_FOCUS", "SCENE_RESOLVE"];
const WHOLE_WINDOW = "*";

export function isSceneLanguage(language) {
  return SCENE_LANGUAGES.has(String(language ?? "").toLowerCase());
}

const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
const bytes = (text) => new TextEncoder().encode(text).length;

// ---------------------------------------------------------------------------------------------
// The check. A small reader for the part of JSON Schema that Aurelia's contract uses, so the
// rules are Aurelia's file and not a second copy of them written by hand.

const compiled = new Map();
function pattern(source) {
  let found = compiled.get(source);
  if (!found) compiled.set(source, (found = new RegExp(source, "u")));
  return found;
}

function isType(value, type) {
  if (type === "integer") return Number.isInteger(value);
  if (type === "number") return typeof value === "number" && Number.isFinite(value);
  if (type === "null") return value === null;
  if (type === "array") return Array.isArray(value);
  if (type === "object") return isObject(value);
  return typeof value === type;
}

// The two formats the contract names, held to the calendar and the clock the way Aurelia's own
// tests hold them: 2026-02-30 is not a day, and a time needs its zone.
const DAYS_IN = [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
function isDay(text) {
  const found = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  if (!found) return false;
  const [year, month, day] = found.slice(1).map(Number);
  const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  return month >= 1 && month <= 12 && day >= 1 && day <= (month === 2 && leap ? 29 : DAYS_IN[month]);
}
function isClock(text) {
  const found = /^(\d{2}):(\d{2}):(\d{2})(?:\.\d+)?(?:z|([+-])(\d{2})(?::?(\d{2}))?)$/i.exec(text);
  if (!found) return false;
  const [hour, minute, second] = [found[1], found[2], found[3]].map(Number);
  const [zoneHours, zoneMinutes] = [Number(found[5] ?? 0), Number(found[6] ?? 0)];
  if (zoneHours > 23 || zoneMinutes > 59) return false;
  if (hour <= 23 && minute <= 59 && second < 60) return true;
  // A leap second is the last second of a day, counted in UTC.
  const sign = found[4] === "-" ? -1 : 1;
  const utcMinute = minute - zoneMinutes * sign;
  const utcHour = hour - zoneHours * sign - (utcMinute < 0 ? 1 : 0);
  return (utcHour === 23 || utcHour === -1) && (utcMinute === 59 || utcMinute === -1) && second < 61;
}
const FORMATS = {
  date: isDay,
  "date-time": (text) => { const parts = text.split(/t|\s/i); return parts.length === 2 && isDay(parts[0]) && isClock(parts[1]); },
};

const deref = (schema) => (schema.$ref ? SCHEMA.$defs[schema.$ref.slice("#/$defs/".length)] : schema);
const named = (at) => at || "The scene";
const inside = (at, key) => (at ? `${at}.${key}` : key);

/** The first way `value` breaks `schema`, as a sentence, or null when it does not. */
function problem(schema, value, at) {
  if (schema.$ref) {
    const found = problem(deref(schema), value, at);
    if (found) return found;
  }
  if ("const" in schema && value !== schema.const) return `${named(at)} must be ${JSON.stringify(schema.const)}.`;
  if (schema.enum && !schema.enum.includes(value)) return `${named(at)} must be one of: ${schema.enum.join(", ")}.`;
  if (schema.type) {
    const types = [].concat(schema.type);
    if (!types.some((type) => isType(value, type))) return `${named(at)} must be ${types.join(" or ")}.`;
  }
  if (typeof value === "string") {
    const length = [...value].length;
    if (schema.minLength !== undefined && length < schema.minLength) return `${named(at)} is empty or too short.`;
    if (schema.maxLength !== undefined && length > schema.maxLength) return `${named(at)} is longer than ${schema.maxLength} characters.`;
    if (schema.pattern && !pattern(schema.pattern).test(value)) return `${named(at)} is not written the way Aurelia expects.`;
    if (Object.hasOwn(FORMATS, schema.format ?? "") && !FORMATS[schema.format](value)) return `${named(at)} is not a ${schema.format === "date" ? "day on the calendar, written YYYY-MM-DD" : "date and time with its zone"}.`;
  }
  if (typeof value === "number") {
    if (schema.minimum !== undefined && value < schema.minimum) return `${named(at)} must be at least ${schema.minimum}.`;
    if (schema.maximum !== undefined && value > schema.maximum) return `${named(at)} must be at most ${schema.maximum}.`;
    if (schema.exclusiveMinimum !== undefined && value <= schema.exclusiveMinimum) return `${named(at)} must be more than ${schema.exclusiveMinimum}.`;
  }
  if (Array.isArray(value)) {
    if (schema.minItems !== undefined && value.length < schema.minItems) return `${named(at)} needs at least ${schema.minItems}.`;
    if (schema.maxItems !== undefined && value.length > schema.maxItems) return `${named(at)} holds more than ${schema.maxItems}.`;
    const fixed = schema.prefixItems ?? [];
    for (let index = 0; index < value.length; index += 1) {
      const rule = fixed[index] ?? schema.items;
      if (rule === false) return `${named(at)} holds more than ${fixed.length}.`;
      const found = isObject(rule) ? problem(rule, value[index], `${at}[${index}]`) : null;
      if (found) return found;
    }
  }
  if (isObject(value)) {
    for (const key of schema.required ?? []) if (!Object.hasOwn(value, key)) return `${named(at)} is missing "${key}".`;
    if (schema.maxProperties !== undefined && Object.keys(value).length > schema.maxProperties) return `${named(at)} holds more than ${schema.maxProperties} named values.`;
    const known = schema.properties ?? {};
    for (const [key, item] of Object.entries(value)) {
      if (schema.propertyNames && problem(schema.propertyNames, key, "")) return `${inside(at, key)} is not a name Aurelia accepts there.`;
      if (Object.hasOwn(known, key)) {
        const found = problem(known[key], item, inside(at, key));
        if (found) return found;
      } else if (schema.additionalProperties === false) {
        return `${inside(at, key)} is not part of a scene. A scene says what things mean, never how they look.`;
      } else if (isObject(schema.additionalProperties)) {
        const found = problem(schema.additionalProperties, item, inside(at, key));
        if (found) return found;
      }
    }
  }
  for (const part of schema.allOf ?? []) {
    const found = problem(part, value, at);
    if (found) return found;
  }
  if (schema.if && problem(schema.if, value, at) === null && schema.then) {
    const found = problem(schema.then, value, at);
    if (found) return found;
  }
  for (const choice of [schema.anyOf, schema.oneOf]) {
    if (!choice || choice.some((part) => problem(part, value, at) === null)) continue;
    // Say why the branch that was meant fails, when the value names its own type.
    const meant = isObject(value) && choice.map(deref).find((part) => part.properties?.type?.const === value.type);
    return meant ? problem(meant, value, at) : `${named(at)} is not a value Aurelia accepts there.`;
  }
  return null;
}

/** A focus from the HUD is already named for the wire, including the conversation prefix. */
export function isSceneFocus(message) {
  return isObject(message) && message.type === "SYNC_FOCUS" && problem(SCHEMA.$defs.sync_focus, message, "") === null;
}

/**
 * Checks Scene v1 messages shared by chat scenes, cards and snapshots.
 * Answers `{ ok: true, messages }` or `{ ok: false, error }` with a sentence saying why.
 *
 * Only the messages a provider may send pass. Aurelia checks the rest when it receives them
 * (two windows with one id, a trace shorter than its axis) and says so, which the chat shows.
 */
export function parseScene(source) {
  const bad = (error) => ({ ok: false, error });
  if (typeof source !== "string" || !source.trim()) return bad("The scene block is empty.");
  if (bytes(source) > MAX_SCENE_BYTES) return bad("The scene is larger than Aurelia accepts (4 MiB).");
  let raw;
  try {
    raw = JSON.parse(source);
  } catch (error) {
    return bad(`The scene is not valid JSON: ${error instanceof Error ? error.message : String(error)}`);
  }
  const list = Array.isArray(raw) ? raw : [raw];
  if (!list.length) return bad("The scene block is empty.");
  if (list.length > MAX_MESSAGES) return bad(`A scene block holds at most ${MAX_MESSAGES} messages.`);
  const messages = [];
  for (const item of list) {
    if (!isObject(item)) return bad("A scene message must be a JSON object.");
    if (!PROVIDER_SENDS.includes(item.type)) {
      return bad(typeof item.type === "string" && /^[A-Z_]{1,32}$/.test(item.type)
        ? `Only Aurelia sends ${item.type}. A scene block may hold ${PROVIDER_SENDS.join(", ")}.`
        : `A scene message needs a "type": ${PROVIDER_SENDS.join(", ")}.`);
    }
    // Aurelia's bus writes `provider` itself, so whatever the writer put there is dropped.
    const { provider: _provider, ...message } = item;
    const why = problem(SCHEMA, message, "");
    if (why) return bad(why);
    if (message.storyline_id.length > MAX_STORYLINE_ID) return bad(`storyline_id is longer than ${MAX_STORYLINE_ID} characters.`);
    messages.push(message);
  }
  return { ok: true, messages };
}

/** Only cards and snapshots may address a card's window, even for focus or resolve. */
export function parseSceneFence(source) {
  const parsed = parseScene(source);
  if (parsed.ok && parsed.messages.some(message => message.storyline_id.startsWith(CARD_PREFIX))) {
    return { ok: false, error: `Storyline IDs starting with "${CARD_PREFIX}" are reserved for HUD cards. Choose a different storyline_id.` };
  }
  return parsed;
}

// ---------------------------------------------------------------------------------------------
// Which conversation a storyline belongs to. Two conversations may both call theirs "story-1",
// and Aurelia would then merge them into one. So the id is marked with the conversation on its
// way out, and the mark is taken off what comes back.

function mark(conversation) {
  let hash = 0x811c9dc5;
  for (const unit of new TextEncoder().encode(String(conversation))) hash = Math.imul(hash ^ unit, 0x01000193);
  return `c${(hash >>> 0).toString(16).padStart(8, "0")}.`;
}

/** The storyline's name on the bus. */
export const wireStoryline = (conversation, storylineId) => `${mark(conversation)}${storylineId}`;

/**
 * A copy of `message` named for the bus. With `captionsOnly`, a storyline is told in captions
 * and not spoken: Consilium asks for that while it is reading the reply aloud itself, so the
 * two voices never talk over each other.
 */
export function toWire(message, conversation, { captionsOnly = false } = {}) {
  const out = { ...message, storyline_id: wireStoryline(conversation, message.storyline_id) };
  if (captionsOnly && message.type === "SCENE_SPAWN") out.briefing = { ...(message.briefing ?? {}), voice: "off" };
  return out;
}

/** The storyline's own name, when `wireId` belongs to `conversation`; otherwise null. */
export function fromWire(wireId, conversation) {
  const prefix = mark(conversation);
  return typeof wireId === "string" && wireId.startsWith(prefix) ? wireId.slice(prefix.length) : null;
}

// ---------------------------------------------------------------------------------------------
// A scene in plain words.

const KIND = {
  chart_diff: "chart", split_diff: "comparison", entity_card: "card", timeline: "timeline",
  map_pin: "map", image_canvas: "image", action_deck: "choices",
};
const show = (value) => (value === null || value === undefined ? "—" : typeof value === "number" ? String(Number(value.toFixed(6))) : String(value));
const withUnit = (value, unit) => (value === null || value === undefined ? "—" : `${show(value)}${unit ? ` ${unit}` : ""}`);
const spaced = (word) => String(word ?? "").toLowerCase().replaceAll("_", " ");

function rowsOf(window) {
  const data = window.payload ?? {};
  switch (window.component) {
    case "chart_diff":
      return (data.x_axis ?? []).map((tick, index) => ({
        key: tick,
        name: tick,
        text: `${tick}: ${data.current?.label ?? "now"} ${withUnit(data.current?.values?.[index], data.unit)}, ${data.baseline?.label ?? "before"} ${withUnit(data.baseline?.values?.[index], data.unit)}`,
      }));
    case "split_diff":
      return (data.rows ?? []).map((row) => ({
        key: row.key,
        name: row.label ?? row.key,
        text: `${row.label ?? row.key}: ${data.left_label} ${withUnit(row.left, data.unit)} → ${data.right_label} ${withUnit(row.right, data.unit)}`,
      }));
    case "entity_card":
      return [
        { key: WHOLE_WINDOW, name: data.name, text: [data.name, data.subtitle].filter(Boolean).join(" — ") },
        ...(data.fields ?? []).map((field) => ({ key: field.key, name: field.label ?? field.key, text: `${field.label ?? field.key}: ${show(field.value)}` })),
      ];
    case "timeline":
      return (data.events ?? []).map((event) => ({ key: event.id, name: event.label, text: [event.ts, event.label, event.entity_ref && `(${event.entity_ref})`].filter(Boolean).join(" ") }));
    case "map_pin":
      return (data.pins ?? []).map((pin) => ({ key: pin.id, name: pin.label, text: `${pin.label} (${show(pin.lat)}, ${show(pin.lon)})` }));
    case "image_canvas":
      return [
        { key: WHOLE_WINDOW, name: data.alt, text: [data.alt, data.caption].filter(Boolean).join(" — ") },
        ...(data.regions ?? []).map((region) => ({ key: region.id, name: region.label, text: region.label })),
      ];
    case "action_deck":
      return [
        ...(data.prompt ? [{ key: WHOLE_WINDOW, name: data.prompt, text: data.prompt }] : []),
        ...(data.actions ?? []).map((action) => ({ key: action.id, name: action.label, text: `Choice: ${action.label}` })),
      ];
    default:
      return [];
  }
}

/**
 * What one SCENE_SPAWN holds, ready to list: its windows, a line for every element a link or a
 * focus can name (`key` is its id, `name` what a person would call it), the links in words, and
 * the sentences of its briefing.
 */
export function describeScene(spawn) {
  const windows = (spawn.windows ?? []).map((window) => ({
    id: window.id, title: window.title, component: window.component, kind: KIND[window.component] ?? window.component,
    severity: window.severity ?? "info", rows: rowsOf(window),
  }));
  const label = (windowId, key) => {
    const window = windows.find((item) => item.id === windowId);
    if (!window) return windowId;
    if (key === WHOLE_WINDOW) return window.title;
    // Said by what the element is called, not by its id: "Deploy v2.4.1", not "ev_1".
    return `${window.title}: ${window.rows.find((row) => row.key === key)?.name ?? key}`;
  };
  return {
    storyline: spawn.storyline_id,
    title: spawn.title || windows[0]?.title || spawn.storyline_id,
    phase: spawn.phase ?? "CHAIN",
    hypothesis: spawn.hypothesis ?? "",
    windows,
    links: (spawn.links ?? []).map((link) => ({
      from: { window: link.from_window, key: link.from_key }, to: { window: link.to_window, key: link.to_key },
      relation: link.relation ?? "CORRELATED",
      text: `${label(link.from_window, link.from_key)} ↔ ${label(link.to_window, link.to_key)} (${spaced(link.relation ?? "CORRELATED")})`,
    })),
    beats: (spawn.briefing?.beats ?? []).map((beat) => beat.say),
    sources: (spawn.briefing?.sources ?? []).map((source) => [source.label, source.at].filter(Boolean).join(", ")),
  };
}

/** The whole fence as text: what the chat shows when Aurelia is not there to draw it. */
export function sceneText(messages) {
  const out = [];
  for (const message of messages) {
    if (message.type === "SCENE_RESOLVE") {
      out.push(`Resolved: ${message.summary_badge || message.storyline_id}`);
    } else if (message.type === "SYNC_FOCUS") {
      if (message.active !== false) out.push(`Look at ${message.focus_key === WHOLE_WINDOW ? message.source_window : `${message.focus_key} in ${message.source_window}`}.`);
    } else {
      const scene = describeScene(message);
      out.push(scene.title);
      if (scene.hypothesis) out.push(scene.hypothesis);
      for (const beat of scene.beats) out.push(beat);
      for (const window of scene.windows) {
        out.push("", `${window.title} (${window.kind}${window.severity === "warning" || window.severity === "critical" ? `, ${window.severity}` : ""})`);
        for (const row of window.rows) if (row.text) out.push(`  ${row.text}`);
      }
      if (scene.links.length) out.push("", "Linked:", ...scene.links.map((link) => `  ${link.text}`));
      if (scene.sources.length) out.push("", `Sources: ${scene.sources.join("; ")}`);
    }
  }
  return out.join("\n").trim();
}

// ---------------------------------------------------------------------------------------------
// What the conversation says about its storylines. Rebuilt from the messages, so it survives a
// restart and is the same on every linked computer.

function sceneFences(event) {
  if (event.kind !== "message" || typeof event.text !== "string" || !event.text.includes("```")) return [];
  return closedFences(event.text).filter((fence) => isSceneLanguage(fence.lang));
}

/**
 * Every storyline in `events`, newest state: who wrote it, its title, its windows and what
 * each choice in it is called, and how it ended if it has.
 */
export function indexScenes(events) {
  const stories = new Map();
  for (const event of events.slice(-NEWEST_EVENTS)) {
    if (event.kind === "message" && event.sender === "human") {
      // A saved answer survives another Show, a reconnect or a restart. Quotes
      // and command output are not choices.
      const text = event.text?.trim() ?? "";
      const choice = text.startsWith(SCENE_ACTION_PREFIX) && !text.includes("\n") && readSceneActionLine(text);
      if (choice) {
        const deck = stories.get(choice.storyline_id)?.windows.get(choice.window);
        if (deck?.origin && deck.rows.some(row => row.key === choice.action_id)) {
          const { recipient } = JSON.parse(text.slice(SCENE_ACTION_PREFIX.length));
          const source = deck.origin.sourceEvent?.split("/")[1] ?? deck.origin.eventId;
          if (!recipient || (recipient.agent === deck.origin.sender && recipient.event === source)) deck.answered = true;
        }
      }
    }
    for (const fence of sceneFences(event)) {
      const parsed = parseSceneFence(fence.code);
      if (!parsed.ok) continue;
      for (const message of parsed.messages) {
        const id = message.storyline_id;
        if (message.type === "SCENE_SPAWN") {
          const scene = describeScene(message);
          const known = stories.get(id);
          // A storyline that comes back after it was resolved starts again.
          const story = known && !known.resolved ? known : { id, title: "", windows: new Map(), resolved: null, author: event.sender, eventId: event.id, at: event.ts };
          story.author = event.sender;
          if (message.title || !story.title) story.title = scene.title;
          // A different AI may add another window to this storyline. An existing
          // deck still belongs to the message that actually supplied its choices.
          scene.windows.forEach((window, i) => {
            if (window.component === "action_deck") {
              const raw = message.windows[i];
              const previous = story.windows.get(window.id)?.origin;
              window.origin = {
                eventId: event.id, sender: event.sender, conversation: event.conversation,
                via: event.via ?? undefined, sourceEvent: event.source_event ?? undefined,
                version: raw.version ?? null, source: JSON.stringify(raw),
                ambiguous: !!previous && (previous.ambiguous || previous.sender !== event.sender
                  || previous.sourceEvent?.split("/")[0] !== event.source_event?.split("/")[0]),
              };
            }
            story.windows.set(window.id, window);
          });
          stories.set(id, story);
        } else if (message.type === "SCENE_RESOLVE" && stories.has(id)) {
          const story = stories.get(id);
          story.resolved = message.summary_badge || story.title || "Resolved";
        }
      }
    }
  }
  return stories;
}

/**
 * The scenes that should go to Aurelia now: closed fences in messages newer than `freshMs`
 * that have not been sent. An old conversation opened again sends nothing by itself; the chip
 * has a button for that.
 */
export function pendingScenes(events, { now, sent, freshMs = FRESH_MS }) {
  const out = [];
  for (const event of events.slice(-NEWEST_EVENTS)) {
    if (now - event.ts > freshMs) continue;
    sceneFences(event).forEach((fence, index) => {
      const key = `${event.id}#${index}`;
      if (sent.has(key)) return;
      const parsed = parseSceneFence(fence.code);
      if (parsed.ok) out.push({ key, eventId: event.id, author: event.sender, messages: parsed.messages });
    });
  }
  return out;
}

// ---------------------------------------------------------------------------------------------
// A click in Aurelia, as the one line the AI is told.

const stable = (value) => JSON.stringify(value, Object.keys(value).sort());

/** `SCENE-ACTION: {...}` for a choice made in an Aurelia window. */
export function sceneActionLine({ storyline_id, window, action_id, label }) {
  return `${SCENE_ACTION_PREFIX} ${stable({ storyline_id, window, action_id, ...(label ? { label } : {}) })}`;
}

/**
 * Sends one choice and keeps the chip's words true: the choice shows as made while `send` runs
 * and after it, and a failed one says so instead. True when it was sent.
 */
export async function deliverChoice(known, label, send) {
  known.chosen = label;
  known.unsent = "";
  try {
    await send();
    return true;
  } catch (error) {
    known.chosen = "";
    known.unsent = `Your choice ${label} was not sent: ${error instanceof Error ? error.message : String(error)}. Choose again in Aurelia.`;
    return false;
  }
}

/** Reads a `SCENE-ACTION:` line back, or null when the line is not one. */
export function readSceneActionLine(text) {
  const at = typeof text === "string" ? text.indexOf(SCENE_ACTION_PREFIX) : -1;
  if (at < 0) return null;
  let raw;
  try { raw = JSON.parse(text.slice(at + SCENE_ACTION_PREFIX.length).split("\n")[0]); } catch { return null; }
  if (!isObject(raw) || typeof raw.storyline_id !== "string" || typeof raw.window !== "string" || typeof raw.action_id !== "string") return null;
  return { storyline_id: raw.storyline_id, window: raw.window, action_id: raw.action_id, label: typeof raw.label === "string" ? raw.label : "" };
}

/** Aurelia counts an answer's payload as compact JSON; a schema cannot state that rule. */
export const MAX_ACTION_PAYLOAD_CHARS = 4000;

/**
 * Aurelia's USER_ACTION, read against Aurelia's own definition of it and nothing looser: the
 * three ids, an optional `version` (a whole number from 1 to 1,000,000) and an optional
 * `payload` (at most 8 named values, each a line or block of text up to 2,000 characters, a
 * number within ±1e18, true or false, a list of up to 64 ids, or one level of up to 32 named
 * values of those simple kinds; 4,000 characters as compact JSON in all). Any other field, or a
 * value outside those bounds, makes the whole message unread: null.
 *
 * What comes back is a copy that holds only those five things. It is data about a choice. Nothing
 * in it is a command, and nothing here treats it as one.
 */
export function readUserAction(message) {
  if (!isObject(message) || message.type !== "USER_ACTION" || problem(SCHEMA.$defs.user_action, message, "")) return null;
  const version = Object.hasOwn(message, "version") ? message.version : null;
  let payload = null;
  if (Object.hasOwn(message, "payload")) {
    const compact = JSON.stringify(message.payload);
    if (compact.length > MAX_ACTION_PAYLOAD_CHARS) return null;
    payload = JSON.parse(compact);
  }
  return { storyline_id: message.storyline_id, source_window: message.source_window, action_id: message.action_id, version, payload };
}

/**
 * Turns Aurelia's USER_ACTION into the line for the AI, using the conversation's own record of
 * the storyline for the choice's label. Answers null when the message is not within the
 * contract's bounds (`readUserAction`), the storyline is not this conversation's, or the window
 * is not a deck of choices in it. A deck's click is three ids and perhaps the window's version;
 * one that also carries a payload is not a click in a deck, and is refused.
 *
 * An answer given in one of Consilium's own cards on the HUD is not read here: it becomes that
 * card's own action (card-scene.mjs), by the path a click on the card in the chat takes.
 */
export function actionFromAurelia(message, conversation, stories) {
  const read = readUserAction(message);
  if (!read || read.payload !== null) return null;
  const id = fromWire(read.storyline_id, conversation);
  const story = id === null ? undefined : stories.get(id);
  const window = story?.windows.get(read.source_window);
  if (!story || story.resolved || !window?.origin || window.component !== "action_deck") return null;
  if (window.origin.version !== null && window.origin.version !== read.version) return null;
  const row = window.rows.find((item) => item.key === read.action_id);
  if (!row) return null;
  return { author: window.origin.sender, origin: window.origin, line: sceneActionLine({ storyline_id: id, window: window.id, action_id: read.action_id, label: row.name }) };
}

/** Recheck the exact deck handed to Aurelia before sending a human choice. */
export async function sceneReply(api, conversation, choice, ready) {
  const { origin } = choice;
  const picked = readSceneActionLine(choice.line);
  if (!picked || !origin || origin.ambiguous) throw new Error("The original scene author cannot be verified");
  const recipient = await replyRecipient(api, conversation, origin, ready);
  if (!recipient) throw new Error("The AI that posted these choices is unavailable. Check the council and linked computers");
  const events = orderConversationEvents(await api.load(conversation));
  const story = indexScenes(events).get(picked.storyline_id);
  const deck = story?.windows.get(picked.window);
  const current = deck?.origin;
  if (!current || story.resolved || current.ambiguous || current.conversation !== conversation
    || current.eventId !== origin.eventId || current.sender !== origin.sender || current.via !== origin.via
    || current.sourceEvent !== origin.sourceEvent || current.source !== origin.source
    || !deck.rows.some(row => row.key === picked.action_id && row.name === picked.label)) {
    throw new Error("The deck has changed or closed. Open the current scene in its chat");
  }
  if (deck.answered) throw new Error("This deck was already answered");
  // Mentions in an AI-written label are data. Only the checked handle may route the message.
  const body = JSON.stringify(picked).replaceAll("@", "\\u0040");
  const line = SCENE_ACTION_PREFIX + " " + body.slice(0, -1) + ',"recipient":' + JSON.stringify(recipient) + "}";
  return { line, to: recipient.node ? [] : [recipient.agent] };
}
