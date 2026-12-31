// What the Control Room knows about its tiles, apart from drawing them: the stations they stand
// in, the state each one shows, how they are found, and where an arrow key goes next.

/** The stations of the Control Room, in the order they are read. */
export const STATIONS = [
  { id: "direct", title: "Direct", what: "Give the council work and steer it" },
  { id: "know", title: "Know", what: "What the council remembers and can find" },
  { id: "build", title: "Build", what: "Projects, tools and the proof that they work" },
  { id: "guard", title: "Guard", what: "What an AI may do, and the record of it" },
  { id: "local", title: "Local", what: "Models that run on your own computers" },
  { id: "reach", title: "Reach", what: "Other computers, your phone, voice and servers" },
  { id: "measure", title: "Measure", what: "What was used, finished and got better" },
  { id: "app", title: "App", what: "Consilium itself" },
];

const STATION_OF_PANE = {
  access: "guard", council: "direct", tools: "build", "voice-packs": "reach",
  "model-packs": "local", connections: "reach", appearance: "app", application: "app",
};
/** The station of a switch that no feature has given a tile of its own, from its Settings pane. */
export const stationOfPane = (pane) => (Object.hasOwn(STATION_OF_PANE, pane) ? STATION_OF_PANE[pane] : "app");

/**
 * The states a tile can show, most pressing first. `filter` is the lamp it is counted under;
 * `mark` is drawn beside the words, so that no state is told by colour alone.
 */
export const STATES = {
  failed: { word: "Failed", filter: "needs" },
  needs: { word: "Needs you", filter: "needs" },
  working: { word: "Working", filter: "working" },
  on: { word: "On", filter: "on" },
  off: { word: "Off", filter: "off" },
  ready: { word: "Ready", filter: "ready" },
};
const clean = (state) => (state && Object.hasOwn(STATES, state.kind)
  ? { kind: state.kind, text: (typeof state.text === "string" && state.text.trim()) || STATES[state.kind].word } : null);

/**
 * What a tile shows. A switch that is off wins over whatever its feature last said, because
 * nothing of a switched-off feature is at work. After that the feature knows best (`reported` is
 * what it said by itself, `own` what it works out from the window), and a switch that is on with
 * nothing more to say is simply on.
 */
export function tileState({ capability, reported, own }) {
  if (capability) {
    if (capability.saving) return { kind: "working", text: capability.on ? "Switching off" : "Switching on" };
    if (!capability.on) return { kind: "off", text: capability.known === false ? "Not in this version" : STATES.off.word };
  }
  return clean(reported) ?? clean(own) ?? (capability
    ? { kind: "on", text: STATES.on.word } : { kind: "ready", text: STATES.ready.word });
}

/** How many tiles stand under each lamp. */
export function countStates(states) {
  const counts = { all: 0, needs: 0, working: 0, on: 0, off: 0, ready: 0 };
  for (const state of states) { counts.all += 1; counts[STATES[state.kind].filter] += 1; }
  return counts;
}
export const passes = (filter, state) => filter === "all" || STATES[state.kind].filter === filter;

const words = (text) => String(text ?? "").toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");

/**
 * How well a tile answers what was typed: 0 is not at all. Every word must be found somewhere. A
 * word in the title counts most, at the start of one more than inside it.
 */
export function searchScore(query, { title = "", keywords = "", note = "" }) {
  const asked = words(query).split(/\s+/).filter(Boolean);
  if (!asked.length) return 1;
  const inTitle = words(title), inKeys = words(keywords), inNote = words(note);
  let score = 0;
  for (const word of asked) {
    if (inTitle.startsWith(word)) score += 8;
    else if (inTitle.includes(` ${word}`)) score += 6;
    else if (inTitle.includes(word)) score += 4;
    else if (inKeys.includes(word)) score += 3;
    else if (inNote.includes(word)) score += 1;
    else return 0;
  }
  return score;
}

/**
 * Where an arrow key goes from box `at`, by where the boxes are on the screen: the grid's columns
 * change with the window and with the station. Left and right walk the reading order; up and down
 * go to the nearest row that way, to the box closest to the same place in it. -1 is "nowhere".
 */
export function nextBox(key, at, boxes) {
  if (!boxes.length) return -1;
  if (at < 0) return key === "ArrowUp" || key === "ArrowLeft" || key === "End" ? boxes.length - 1 : 0;
  if (key === "Home") return 0;
  if (key === "End") return boxes.length - 1;
  if (key === "ArrowRight") return at + 1 < boxes.length ? at + 1 : -1;
  if (key === "ArrowLeft") return at - 1;
  if (key !== "ArrowDown" && key !== "ArrowUp") return -1;
  const from = boxes[at], down = key === "ArrowDown", middle = (box) => box.left + box.width / 2;
  const beyond = boxes.map((box, index) => ({ box, index }))
    .filter(({ box }) => (down ? box.top > from.top + 1 : box.top < from.top - 1));
  if (!beyond.length) return -1;
  const row = down ? Math.min(...beyond.map(({ box }) => box.top)) : Math.max(...beyond.map(({ box }) => box.top));
  return beyond.filter(({ box }) => Math.abs(box.top - row) <= 1)
    .reduce((best, now) => (Math.abs(middle(now.box) - middle(from)) < Math.abs(middle(best.box) - middle(from)) ? now : best)).index;
}

/**
 * What one AI is doing, for the strip along the top of the Control Room. `speaking` are the ids
 * answering now. `left` is what remains of its allowance in percent, or null when nobody says.
 */
export function memberState(agent, speaking, now) {
  const left = agent.usage ? agent.usage.overall?.remaining_percent ?? agent.usage.remaining_percent : null;
  if (speaking.includes(agent.id)) return { kind: "working", text: "Answering", left };
  if (agent.local_power === "starting") return { kind: "working", text: "Starting", left };
  if (agent.local_power === "off") return { kind: "off", text: "Off", left };
  if (!agent.available) return { kind: "needs", text: agent.path ? "Sign in" : "Not installed", left };
  if ((agent.benched_until && agent.benched_until > now) || (left !== null && left <= 0 && !agent.gemini_lowest_retry)) return { kind: "failed", text: "Out of usage", left };
  return { kind: "ready", text: "Ready", left };
}
