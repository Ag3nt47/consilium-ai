// The conversations the promotional video plays: a council launching "Skylark", a backyard
// weather station kit. Everything here is invented for the video. Each scene is handed to the
// app's browser demo as `?scene=script` (src/demo.ts), so the cards, command boxes, task board
// and requests on screen are drawn by the app itself from this data.

const fenced = (lang, value) => `\`\`\`${lang}\n${JSON.stringify(value)}\n\`\`\``;
export const card = (widget_id, type, title, data, version = 1) =>
  fenced("widget", { widget_id, type, version, title, lifecycle_state: "ready", source_run_id: "skylark", data });
const round = (value, places = 2) => Math.round(value * 10 ** places) / 10 ** places;
/** The id the demo gives the line at `index` of a scene's script; a command's result points at it. */
const lineId = (index) => `build-${101 + index}`;
const ran = (who, index, seconds, output, minutes, exit = "exit 0, succeeded") =>
  ({ sender: "human", minutes, text: `Ran command from ${who}'s message (${exit}, ${seconds} s):\n\`\`\`text\n${output}\n\`\`\`\n(command ref ${lineId(index)}#0)` });

// ---- Cards ------------------------------------------------------------------------------------

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/** A week of temperatures, one reading every three hours: the kit in the garden against the airport. */
const week = (lift, wobble) => Array.from({ length: 57 }, (_, i) => {
  const hours = i * 3, day = hours / 24;
  const daily = -Math.cos(((hours % 24) - 3) / 24 * 2 * Math.PI);
  const front = 3.2 * Math.sin((day - 1.2) * 0.9) - (day > 4.4 && day < 5.6 ? 2.6 : 0);
  return [round(day, 3), round(7.5 + lift + 3.4 * daily + front + wobble * Math.sin(i * 1.9), 1)];
});
export const readingsChart = card("readings", "chart", "Prototype week: Skylark against the airport", {
  kind: "line", unit: " °C", x_label: "Day of the week (0 = Monday)", y_label: "Air temperature",
  series: [{ name: "Skylark prototype", points: week(0.3, 0.35) }, { name: "Airport station, 4 km away", points: week(0, 0.12) }],
});
export const rainChart = card("rain", "chart", "Rain caught each day", {
  kind: "bar", unit: " mm", categories: DAYS,
  series: [{ name: "Skylark prototype", values: [0.4, 6.2, 11.8, 2.1, 0, 14.6, 3.3] }, { name: "Airport station", values: [0.2, 5.8, 12.4, 1.9, 0, 15.1, 3.0] }],
});
export const stationMap = card("test-site", "map", "Where the prototype stands", { latitude: 60.3913, longitude: 5.3221, zoom: 12, label: "Skylark prototype, Bergen" });
export const launchTimeline = card("road-to-launch", "timeline", "Road to launch day", {
  items: [
    { id: "beta", label: "Twelve beta stations in gardens", start: "2027-01-11", end: "2027-02-05", owner: "Gemini", status: "done" },
    { id: "fw", label: "Firmware 1.0 frozen", start: "2027-02-08", end: "2027-02-19", owner: "Claude", status: "running" },
    { id: "housing", label: "Housing: print files and assembly guide", start: "2027-02-10", end: "2027-02-26", owner: "Grok", status: "running" },
    { id: "app", label: "Phone app in both stores", start: "2027-02-22", end: "2027-03-12", owner: "ChatGPT", status: "queued" },
    { id: "kits", label: "First 500 kits packed", start: "2027-03-08", end: "2027-03-19", owner: "DeepSeek", status: "queued" },
    { id: "launch", label: "Launch day", start: "2027-03-23", owner: "You", milestone: true },
  ],
});

/** The station itself, 65 cm tall: a mast, a louvred sensor shield, a solar panel, a rain gauge, a vane and three cups. */
export function stationModel() {
  const white = "#eef3f5", steel = "#b9c4ca", dark = "#27343c", teal = "#1f8a7a", orange = "#ff8c42";
  const parts = [
    { id: "foot", name: "Foot plate", shape: "cylinder", radius: 9, height: 1.2, position: [0, 0.6, 0], color: dark, roughness: 0.7 },
    { id: "mast", name: "Mast", shape: "cylinder", radius: 1.1, height: 60, position: [0, 31.2, 0], color: steel, metalness: 0.85, roughness: 0.3 },
    { id: "box", name: "Electronics housing", shape: "box", size: [10, 13, 6.5], position: [0, 22, 4.2], color: teal, roughness: 0.45 },
    { id: "lid", name: "Housing lid", shape: "box", size: [10.8, 1, 7.3], position: [0, 29, 4.2], color: "#176d61", roughness: 0.45 },
    { id: "led", name: "Status light", shape: "sphere", radius: 0.55, position: [3, 26, 7.6], color: "#3dff8f", glow: true },
    { id: "arm", name: "Rain gauge arm", shape: "box", size: [13, 0.9, 0.9], position: [-6.5, 34, 0], color: steel, metalness: 0.8, roughness: 0.3 },
    { id: "gauge", name: "Rain gauge", shape: "cylinder", radius: 3.1, radius_top: 4.1, height: 8.5, position: [-13, 38, 0], color: white, roughness: 0.5 },
    { id: "gauge-rim", name: "Gauge rim", shape: "torus", radius: 4.1, tube: 0.28, position: [-13, 42.3, 0], rotation: [90, 0, 0], color: dark },
    { id: "panel-arm", name: "Panel bracket", shape: "box", size: [0.9, 0.9, 8], position: [0, 47, -4], color: steel, metalness: 0.8, roughness: 0.3 },
    { id: "panel", name: "Solar panel", shape: "box", size: [15, 0.6, 10.5], position: [0, 49.2, -9.6], rotation: [-32, 0, 0], color: "#16254a", pattern: "checker", color2: "#2b4585", pattern_scale: 7, metalness: 0.5, roughness: 0.25 },
    { id: "vane", name: "Wind vane", shape: "box", size: [15, 0.5, 0.5], position: [0, 56.5, 0], color: dark },
    { id: "vane-tail", parent: "vane", name: "Vane tail", shape: "extrude", outline: [[0, 0], [5.2, 2.6], [5.2, -2.6]], depth: 0.3, position: [-8.6, 0, -0.15], color: orange },
    { id: "vane-nose", parent: "vane", name: "Vane nose", shape: "cone", radius: 0.8, height: 2.6, position: [8.4, 0, 0], rotation: [0, 0, -90], color: orange },
    { id: "rotor", name: "Anemometer hub", shape: "cylinder", radius: 1.3, height: 2.2, position: [0, 62.4, 0], color: dark },
    { id: "rotor-cap", parent: "rotor", name: "Hub cap", shape: "sphere", radius: 1.3, position: [0, 1.1, 0], color: dark },
  ];
  // The shield: five shallow dishes, one above the other, so air reaches the sensor and sun does not.
  for (let i = 0; i < 5; i++) {
    parts.push({ id: `louvre-${i + 1}`, name: `Shield louvre ${i + 1}`, shape: "cylinder", radius: 6.6 - (i === 4 ? 1.4 : 0), radius_top: 4.6 - (i === 4 ? 2.6 : 0), height: 1.5, position: [0, 37.5 + i * 2.3, 0], color: white, roughness: 0.6 });
  }
  for (let i = 0; i < 3; i++) {
    parts.push({ id: `spoke-${i + 1}`, parent: "rotor", name: `Cup arm ${i + 1}`, shape: "cylinder", radius: 0.32, height: 9.5, offset: [0, 4.75, 0], position: [0, 0, 0], rotation: [0, i * 120, 90], color: steel, metalness: 0.8, roughness: 0.3 });
    parts.push({ id: `cup-${i + 1}`, parent: `spoke-${i + 1}`, name: `Cup ${i + 1}`, shape: "sphere", radius: 2.4, position: [0, 10.6, 0], color: orange, roughness: 0.35 });
  }
  parts.push({ name: "Lawn", shape: "lathe", profile: [[0, 0], [60, -0.6], [95, -3], [130, -10]], position: [0, 0, 0], color: "#4c8a4f", pattern: "noise", color2: "#2f6b3c", pattern_scale: 10, scenery: true });
  const spin = (duration, swing) => ({
    tracks: [
      { part: "rotor", rotation: [[0, 0, 0, 0], [duration / 3, 0, -120, 0], [(2 * duration) / 3, 0, -240, 0], [duration, 0, -360, 0]] },
      { part: "vane", rotation: [[0, 0, -swing, 0], [duration * 0.3, 0, swing * 0.7, 0], [duration * 0.62, 0, -swing * 0.3, 0], [duration, 0, -swing, 0]] },
    ],
  });
  return {
    units: "cm",
    note: "65 cm tall. The housing, its lid and the five louvres print without supports; the mast is a 22 mm tube.",
    parts,
    scene: { sky: ["#2d6fb5", "#cfe8f3"], sun: [3, 4, 2.5], haze: 0.2 },
    camera: { from: [58, 50, 84], to: [-2, 33, 0] },
    animations: [
      { id: "breeze", name: "Breeze", duration: 2.4, ...spin(2.4, 16), events: [{ at: 1.2, sound: "tick" }] },
      { id: "gale", name: "Gale", duration: 0.7, ...spin(0.7, 34), events: [{ at: 0, sound: "gust" }] },
      { id: "calm", name: "Calm", duration: 7.5, ...spin(7.5, 5) },
    ],
    sounds: [
      { id: "gust", name: "Gust", layers: [{ wave: "noise", from: 500, to: 260, length: 0.7, volume: 0.5, attack: 0.2, release: 0.3, filter: { type: "bandpass", from: 500, to: 1400 } }] },
      { id: "tick", name: "Reading sent", layers: [{ wave: "sine", from: 1320, to: 1320, length: 0.08, volume: 0.25 }, { wave: "sine", from: 1760, to: 1760, start: 0.1, length: 0.1, volume: 0.25 }] },
    ],
    music: {
      tempo: 92, name: "Fair weather", volume: 0.5, echo: 0.4, beats: 16,
      tracks: [
        { wave: "triangle", pluck: true, volume: 0.5, notes: [[0, "D4", 1], [1, "A4", 1], [2, "F#4", 1], [3, "A4", 1], [4, "B3", 1], [5, "F#4", 1], [6, "D4", 1], [7, "F#4", 1], [8, "G3", 1], [9, "D4", 1], [10, "B3", 1], [11, "D4", 1], [12, "A3", 1], [13, "E4", 1], [14, "C#4", 1], [15, "E4", 1]] },
        { wave: "sine", volume: 0.4, attack: 0.3, release: 0.6, notes: [[0, "D3", 4], [4, "B2", 4], [8, "G2", 4], [12, "A2", 4]] },
        { wave: "kick", volume: 0.35, notes: [0, 4, 8, 12] },
      ],
    },
  };
}
export const stationCard = (version = 1) => card("skylark-station", "model", "Skylark station", stationModel(), version);

/** The meadow the teaser is filmed in: a hill, a cottage, firs and clouds. All of it is scenery. */
export function meadowModel() {
  const parts = [
    { name: "Hill", shape: "lathe", profile: [[0, 0], [70, -1], [140, -6], [230, -18], [340, -40], [460, -70]], position: [0, 0, 0], color: "#4c8a4f", pattern: "noise", color2: "#2f6b3c", pattern_scale: 14, scenery: true },
    { name: "Far ridge", shape: "lathe", profile: [[0, 60], [90, 48], [190, 14], [260, -30]], position: [-420, -40, -520], color: "#3b6f5a", pattern: "noise", color2: "#2b5547", pattern_scale: 8, scenery: true },
    { name: "Second ridge", shape: "lathe", profile: [[0, 90], [120, 66], [240, 18], [330, -40]], position: [380, -50, -640], color: "#467a66", pattern: "noise", color2: "#335e50", pattern_scale: 8, scenery: true },
    { name: "Cottage", shape: "box", size: [46, 26, 34], position: [-120, 6, -60], rotation: [0, 24, 0], color: "#e8dcc6", scenery: true },
    { name: "Cottage roof", shape: "extrude", outline: [[-27, 0], [0, 20], [27, 0]], depth: 38, position: [-128, 19, -76], rotation: [0, 24, 0], color: "#a8503c", scenery: true },
    { name: "Cottage door", shape: "box", size: [8, 15, 1], position: [-113, 0.5, -42.5], rotation: [0, 24, 0], color: "#5a3b2a", scenery: true },
    { name: "Window light", shape: "box", size: [8, 7, 1], position: [-131, 9, -50.6], rotation: [0, 24, 0], color: "#ffd98a", glow: true, scenery: true },
  ];
  [[150, -90, 1], [190, -40, 1.25], [118, -150, 0.85], [-210, 40, 1.1], [-250, -20, 0.9], [230, 80, 1.05], [60, -220, 1.3], [-60, -260, 1.1]].forEach(([x, z, s], i) => {
    const drop = -Math.hypot(x, z) * 0.07;
    parts.push({ name: `Fir trunk ${i + 1}`, shape: "cylinder", radius: 2.2 * s, height: 14 * s, position: [x, drop + 7 * s, z], color: "#6b4a35", scenery: true });
    parts.push({ name: `Fir ${i + 1}`, shape: "cone", radius: 13 * s, height: 44 * s, position: [x, drop + 34 * s, z], color: "#2c6b45", pattern: "noise", color2: "#1e4d33", pattern_scale: 6, scenery: true });
  });
  [[-180, 250, -420, 1.2], [120, 290, -520, 1.6], [330, 230, -300, 1], [-380, 270, -200, 1.3]].forEach(([x, y, z, s], i) => {
    [[0, 0, 0, 34], [30, -6, 6, 26], [-32, -8, -4, 24], [8, 10, -6, 22]].forEach(([dx, dy, dz, r], j) => {
      parts.push({ name: `Cloud ${i + 1}.${j + 1}`, shape: "sphere", radius: r * s, scale: [1.5, 0.7, 1], position: [x + dx * s, y + dy * s, z + dz * s], color: "#ffffff", roughness: 1, opacity: 0.92, scenery: true });
    });
  });
  return {
    units: "cm", note: "A set: a hill above a cottage, eight firs and four clouds.", detail: "medium", parts,
    scene: { sky: ["#3b7fc4", "#f3d9b8"], sun: [-4, 1.6, -3], haze: 0.45, light: 1.05, sun_color: "#ffe2b0", shade: "#35507a" },
    camera: { from: [260, 120, 300], to: [0, 30, 0] },
  };
}
export const meadowCard = card("meadow", "model", "The meadow set", meadowModel());

/** The teaser: five shots, 16.5 seconds. `sketch` is the pencil version posted first. */
export function teaserFilm(sketch) {
  const star = (acts, extra = {}) => ({ who: "station", at: [0, 0, 0], turn: 0, acts, ...extra });
  return {
    note: "Dawn, wind, rain, sun, title. The station is the only actor.", style: "realistic", sketch, twos: false, glow: 0.4,
    cast: [{ id: "station", widget: "skylark-station", name: "Skylark" }, { id: "meadow", widget: "meadow" }],
    shots: [
      { id: "dawn", title: "Dawn on the hill", seconds: 3.6, set: "meadow", cut: "black", cut_seconds: 0.8, note: "Wide. The window light is still on.",
        scene: { sky: ["#23365f", "#f0b48a"], sun: [-4, 0.7, -3], light: 0.85, haze: 0.55, sun_color: "#ffc48a", shade: "#2a3c66" },
        actors: [star([{ play: "calm" }])],
        camera: { from: [[0, 300, 70, 330], [3.6, 210, 58, 250]], to: [0, 34, 0], zoom: 34 },
        say: [{ at: 0.9, seconds: 2.4, text: "Every sky tells a story.", as: "title" }] },
      { id: "wind", title: "The wind picks up", seconds: 3.1, set: "meadow", cut: "cut", note: "Close on the cups. Breeze, then a gust.",
        actors: [star([{ play: "breeze" }, { at: 1.5, play: "gale" }])],
        camera: { from: [[0, 34, 70, 42], [3.1, -30, 66, 40]], to: [0, 60, 0], zoom: 32, shake: 0.12 },
        say: [{ at: 0.4, seconds: 2.4, text: "Wind 22 km/h, from the north-west", as: "caption" }],
        effects: [{ kind: "speed", at: 1.5, seconds: 1.4, amount: 0.25 }], sounds: [{ at: 1.5, sound: "gust" }] },
      { id: "rain", title: "Rain", seconds: 3.4, set: "meadow", cut: "dissolve", note: "Low angle. The gauge fills.",
        scene: { sky: ["#4a5868", "#9aa7b0"], light: 0.6, haze: 0.7, sun_color: "#c9d3da", shade: "#3b4756" }, light: [[0, 0.9], [1.2, 0.6]],
        actors: [star([{ play: "breeze" }])],
        camera: { from: [[0, -62, 22, 58], [3.4, -50, 30, 50]], to: [-8, 40, 0], zoom: 38 },
        say: [{ at: 0.5, seconds: 2.5, text: "Rain 2.4 mm in the last hour", as: "caption" }],
        effects: [{ kind: "rain", at: 0, amount: 0.7 }], sounds: [{ at: 0, sound: "shower" }] },
      { id: "sun", title: "It clears", seconds: 3.2, set: "meadow", cut: "dissolve", cut_seconds: 0.8, note: "Circling. Light returns.",
        light: [[0, 0.7], [2, 1.25]],
        actors: [star([{ play: "calm" }])],
        camera: { from: [[0, 130, 60, -110], [3.2, 170, 70, -30]], to: [0, 40, 0], zoom: 36 },
        say: [{ at: 0.5, seconds: 2.4, text: "It keeps watch, so you don't have to.", as: "subtitle" }],
        effects: [{ kind: "sparkles", at: 1.2, amount: 0.4 }], sounds: [{ at: 1.3, sound: "chime" }] },
      { id: "title", title: "Title", seconds: 3.2, set: "meadow", cut: "dissolve", cut_seconds: 0.7, note: "Wide again, pulling back.",
        actors: [star([{ play: "breeze" }])],
        camera: { from: [[0, 200, 66, 240], [3.2, 290, 90, 340]], to: [0, 36, 0], zoom: 34 },
        say: [{ at: 0.3, seconds: 2.7, text: "SKYLARK", as: "title" }, { at: 1.0, seconds: 2.0, text: "Know your sky.", as: "caption" }],
        effects: [{ kind: "fade", at: 2.6, seconds: 0.6 }] },
    ],
    sounds: [
      { id: "gust", layers: [{ wave: "noise", from: 520, to: 240, length: 1.4, volume: 0.6, attack: 0.3, release: 0.6, filter: { type: "bandpass", from: 400, to: 1500 } }] },
      { id: "shower", layers: [{ wave: "noise", from: 900, to: 900, length: 3.2, volume: 0.35, attack: 0.4, release: 0.8, filter: { type: "highpass", from: 2500, to: 3200 } }] },
      { id: "chime", layers: [{ wave: "sine", from: 880, to: 880, length: 1.2, volume: 0.3, release: 0.9 }, { wave: "sine", from: 1320, to: 1320, start: 0.15, length: 1.1, volume: 0.25, release: 0.9 }] },
    ],
    music: {
      tempo: 88, name: "Know your sky", volume: 0.6, echo: 0.5, beats: 24,
      tracks: [
        { wave: "sine", volume: 0.45, attack: 0.5, release: 1, notes: [[0, "D3", 8], [8, "B2", 8], [16, "G2", 4], [20, "A2", 4]] },
        { wave: "triangle", pluck: true, volume: 0.5, notes: [[2, "F#4", 1], [3, "A4", 1], [4, "D5", 2], [6, "A4", 2], [10, "D4", 1], [11, "F#4", 1], [12, "B4", 2], [14, "F#4", 2], [16, "G4", 1], [17, "B4", 1], [18, "D5", 2], [20, "E5", 2], [22, "D5", 2]] },
      ],
    },
  };
}
export const teaserCard = (version, sketch) => card("teaser", "film", sketch ? "Skylark teaser (pencil)" : "Skylark teaser", teaserFilm(sketch), version);

export const colourPoll = card("housing-colour", "poll", "Housing colour", {
  question: "Which colour ships in the first 500 kits?",
  options: [{ id: "teal", label: "Fjord teal", note: "The prototype's colour" }, { id: "white", label: "Cloud white", note: "Stays coolest in sun" }, { id: "orange", label: "Storm orange", note: "Easy to spot in a hedge" }],
});
export const launchBoard = card("launch-board", "kanban", "Launch board", {
  columns: [
    { id: "todo", title: "To do", cards: [{ id: "k1", title: "Press kit and photos", owner: "Gemini", tag: "marketing" }, { id: "k2", title: "Spare-parts page", owner: "ChatGPT", tag: "web" }] },
    { id: "doing", title: "Doing", cards: [{ id: "k3", title: "Firmware 1.0 freeze", owner: "Claude", tag: "firmware", note: "3 boards, 148 tests" }, { id: "k4", title: "Housing print files", owner: "Grok", tag: "hardware" }, { id: "k5", title: "Assembly guide", owner: "Llama 3", tag: "docs", note: "Written offline" }] },
    { id: "review", title: "In review", cards: [{ id: "k6", title: "Rain gauge calibration", owner: "DeepSeek", tag: "science" }] },
    { id: "done", title: "Done", cards: [{ id: "k7", title: "Beta: 12 gardens, 4 weeks", owner: "Gemini", tag: "beta" }, { id: "k8", title: "Radio range test: 410 m", owner: "DeepSeek", tag: "hardware" }] },
  ],
});
export const dataFlow = card("data-flow", "diagram", "How a reading reaches your phone", {
  code: "flowchart LR\n  S[Sensors<br/>wind, rain, air] --> M[Station board]\n  M -->|radio, every 30 s| G[Home gateway]\n  G -->|your own Wi-Fi| H[(Hub on your computer)]\n  H --> A[Phone app]\n  H --> C[Charts and alerts]\n  G -.->|optional| W[Public weather map]",
  caption: "Readings stay on your network unless you share them.",
});
export const partsTable = card("parts", "table", "Parts in one kit", {
  caption: "Click a column to sort by it.",
  columns: ["Part", "Qty", "Cost (€)", "Source"],
  rows: [["Station board (ESP32-C6)", 1, 6.4, "Assembled"], ["Wind sensor, hall effect", 1, 3.1, "Stock"], ["Rain gauge tipping bucket", 1, 4.75, "Printed + magnet"], ["Air sensor (temp, humidity, pressure)", 1, 2.9, "Stock"], ["Solar panel 2 W", 1, 5.2, "Stock"], ["Cell 18650 and holder", 1, 3.8, "Stock"], ["Mast tube 22 mm × 60 cm", 1, 2.6, "Cut to length"], ["Housing, lid, 5 louvres", 7, 3.4, "Printed"], ["Screws, seals, cable glands", 14, 1.15, "Bagged"]],
});
export const liveStats = card("live", "stats", "The prototype, right now", {
  items: [
    { label: "Air temperature", value: 6.8, unit: "°C", state: "ok" }, { label: "Humidity", value: 81, unit: "%", percent: 81, state: "ok" },
    { label: "Wind", value: 22, unit: "km/h", note: "Gusts to 37", state: "warn" }, { label: "Rain, last hour", value: 2.4, unit: "mm", state: "ok" },
    { label: "Battery", value: 93, unit: "%", percent: 93, state: "ok" }, { label: "Radio link", value: -71, unit: "dBm", note: "410 m to the gateway", state: "ok" },
  ],
});
export const testGrid = card("fw-tests", "matrix", "Firmware 1.0: test grid", {
  columns: ["ESP32-C6", "RP2040", "nRF52"],
  rows: [
    { label: "Sensor drivers", cells: ["pass", "pass", "pass"] }, { label: "Wind maths", cells: ["pass", "pass", "pass"] },
    { label: "Radio protocol", cells: ["pass", "pass", { state: "warn", text: "slow join" }] }, { label: "Deep sleep", cells: ["pass", "pass", "pass"] },
    { label: "Over-the-air update", cells: ["pass", { state: "skip", text: "no radio" }, "pass"] }, { label: "Power budget", cells: ["pass", "pass", "pass"] },
  ],
});
export const releaseSteps = card("release-steps", "steps", "Release 1.0", {
  steps: [
    { id: "s1", title: "Run the suite on all three boards", state: "done", command: "pio test -e esp32c6 -e rp2040 -e nrf52", output: "148 passed, 0 failed", seconds: 41.8 },
    { id: "s2", title: "Build signed images", state: "done", command: "pio run -t sign", output: "3 images, 412 kB largest", seconds: 18.2 },
    { id: "s3", title: "Tag v1.0.0", state: "doing" },
    { id: "s4", title: "Publish to the update server", state: "todo" },
  ],
});
export const configDiff = card("sampling", "diff", "Sampling: proposed changes", {
  changes: [
    { id: "c1", heading: "config/station.toml", before: "report_every_s = 60", after: "report_every_s = 30", note: "Beta testers asked for fresher wind readings." },
    { id: "c2", heading: "config/station.toml", before: "sleep_between_reports = false", after: "sleep_between_reports = true", note: "Keeps the battery above 80% through a dark week." },
  ],
});
export const workTree = card("teaser-plan", "tree", "Teaser: who does what", {
  nodes: [
    { id: "film", label: "A 16-second teaser for Skylark", owner: "Claude", status: "running" },
    { id: "star", parent: "film", label: "The station, as a 3D model", owner: "Grok", status: "done" },
    { id: "set", parent: "film", label: "The meadow set", owner: "Gemini", status: "running" },
    { id: "board", parent: "film", label: "Storyboard in pencil", owner: "Claude", status: "queued" },
    { id: "sound", parent: "film", label: "Wind, rain and music", owner: "DeepSeek", status: "queued" },
    { id: "cut", parent: "film", label: "Final cut and export", owner: "ChatGPT", status: "queued" },
  ],
});
export const setupForm = card("station-setup", "form", "Set up a station", {
  fields: [
    { id: "name", label: "Station name", kind: "text", placeholder: "Garden, north fence", required: true },
    { id: "height", label: "Mast height (cm)", kind: "number", value: 65 },
    { id: "units", label: "Units", kind: "select", options: ["Metric", "Imperial"], value: "Metric" },
    { id: "share", label: "Share readings with the public weather map", kind: "checkbox", value: false },
  ],
});
export const launchDashboard = card("overview", "dashboard", "Skylark at a glance", {
  columns: 2, note: "Each tile is one of the cards above, so a change to any of them shows here too.",
  items: [{ widget: "readings", span: 2 }, { widget: "live" }, { widget: "fw-tests" }, { widget: "road-to-launch", span: 2, height: "medium" }],
});
export const publishApproval = card("publish-gate", "approval", "Publish firmware 1.0.0", {
  action: "Push firmware 1.0.0 to the update server for all 12 beta stations", risk: "medium",
  command: "pio run -t publish --channel stable", blast_radius: "12 beta stations update on their next report", rollback: "Republish 0.9.4; stations fall back within one hour",
});

// ---- Scenes -----------------------------------------------------------------------------------

const ALL = ["gpt", "claude", "gemini", "grok", "deepseek", "llama"];

/** Act one: four requests in the person's own words, and the cards that come back. */
export const askScene = {
  title: "Skylark: launch the weather station kit", workspace: "/projects/skylark",
  tasks: [
    ["Chart the prototype's week", "gpt", 2, 2], ["Map the test site", "gemini", 4, 4], ["Road to launch day", "claude", 5, 5],
    ["Station model for printing", "grok", 7, 7], ["Launch board", "gpt", 11, 11], ["Data flow diagram", "deepseek", 12, 12],
    ["Parts list, written offline", "llama", 13, 13], ["Launch overview", "claude", 15, 15],
  ],
  script: [
    { sender: "human", minutes: 0.1, to: ALL, text: "We're launching Skylark, a backyard weather station kit. Chart last week's readings from the prototype against the airport's." },
    { sender: "gpt", minutes: 0.2, text: `TASK: take #1\nThe prototype tracks the airport station within half a degree all week, and it caught Saturday's cold front twenty minutes earlier.\nTASK: done #1\n${readingsChart}` },
    { sender: "human", minutes: 0.3, to: ALL, text: "Where does the prototype stand, and what's the road to launch day?" },
    { sender: "gemini", minutes: 0.4, text: `TASK: take #2\nIt is on a garden mast above Bergen, about as wet a test site as we could ask for.\nTASK: done #2\n${stationMap}` },
    { sender: "claude", minutes: 0.5, text: `TASK: take #3\nSix weeks from today. Firmware and the housing run side by side; the app follows them.\nTASK: done #3\n${launchTimeline}` },
    { sender: "human", minutes: 0.6, to: ALL, text: "Design the station in 3D so I can print the housing. Make the cups spin in the wind." },
    { sender: "grok", minutes: 0.7, text: `TASK: take #4\nSixty-five centimetres, 26 parts. Breeze, Gale and Calm turn the cups and swing the vane. Turn it, then ask for changes under the card.\nTASK: done #4\n${stationCard()}` },
    { sender: "human", minutes: 0.8, to: ALL, text: "Let me vote on the housing colour, and put the launch on a board." },
    { sender: "claude", minutes: 0.9, text: `Three colours passed the weather test. Your vote decides the first batch.\n${colourPoll}` },
    { sender: "human", minutes: 1.0, to: ["claude"], text: "Vote on \"Which colour ships in the first 500 kits?\": Fjord teal" },
    { sender: "gpt", minutes: 1.1, text: `TASK: take #5\nFjord teal it is. The board has every open piece of the launch; ask under it to move a card.\nTASK: done #5\n${launchBoard}` },
    { sender: "deepseek", minutes: 1.2, text: `TASK: take #6\nHow a reading travels. Nothing leaves your network unless you share it.\nTASK: done #6\n${dataFlow}` },
    { sender: "llama", minutes: 1.3, text: `TASK: take #7\nThe parts list, written on this computer with no connection. One kit costs €33.30 to make.\nTASK: done #7\n${partsTable}` },
    { sender: "gemini", minutes: 1.4, text: `The prototype's readings as they arrive.\n${liveStats}` },
    { sender: "gemini", minutes: 1.45, text: `And the form a new owner fills in. It is sent as a chat message, so it never asks for a secret.\n${setupForm}` },
    { sender: "claude", minutes: 1.5, text: `TASK: take #8\nThe launch on one page, for Monday's review.\nTASK: done #8\n${launchDashboard}\n${testGrid}` },
  ],
};

/** Act two: a command that waits, its real output, changes to accept, and a request to approve. */
export const controlScene = {
  title: "Skylark firmware 1.0: test, tag, publish", workspace: "/projects/skylark-firmware",
  tasks: [["Run the suite on three boards", "claude", 2, 4], ["Review the sampling change", "gpt", 5, 5], ["Tag and publish 1.0.0", "claude", 7, 99]],
  script: [
    { sender: "human", minutes: 0.1, to: ALL, text: "Run the firmware tests on all three boards before anyone tags 1.0." },
    { sender: "claude", minutes: 0.2, text: "TASK: take #1\nNothing gets tagged before the suite is green on every board.\n```bash\npio test -e esp32c6 -e rp2040 -e nrf52\n```" },
    ran("Claude", 1, "41.8", "esp32c6   52 tests   52 passed   14.1 s\nrp2040    47 tests   47 passed   12.9 s   (5 radio tests skipped: no radio)\nnrf52     49 tests   49 passed   14.8 s\n\n148 passed, 0 failed, 5 skipped", 0.3),
    { sender: "claude", minutes: 0.4, text: `Green on all three. The one warning is a slow radio join on the nRF52, inside the limit.\nTASK: done #1\n${testGrid}` },
    { sender: "gpt", minutes: 0.5, text: `TASK: take #2\nTwo changes to how often the station reports. Accept or reject each one.\nTASK: done #2\n${configDiff}` },
    { sender: "consilium", kind: "system", minutes: 0.6, text: "GitHub checks passed for skylark-firmware main @7c2e9d1 (macOS, Windows, Linux)." },
    { sender: "claude", minutes: 0.7, text: `TASK: take #3\nThe images are built and signed.\n${releaseSteps}\n\nREQUEST: Tag v1.0.0 and publish it to the 12 beta stations?` },
  ],
};

/** Act three: one prompt to a short film, step by step. */
export const filmScene = {
  title: "Skylark teaser: one prompt to a film", workspace: "/projects/skylark",
  tasks: [["The station as a 3D model", "grok", 3, 3], ["The meadow set", "gemini", 4, 4], ["Storyboard in pencil", "claude", 5, 5], ["Wind, rain and music", "deepseek", 6, 6], ["Final cut", "gpt", 6, 99]],
  script: [
    { sender: "human", minutes: 0.1, to: ALL, text: "Make a 16-second teaser film for Skylark: dawn, wind, rain, then the sun. Show me every step." },
    { sender: "claude", minutes: 0.2, text: `Five shots, one actor. Here is who does what.\n${workTree}` },
    { sender: "grok", minutes: 0.3, text: `TASK: take #1\nThe star of the film is the model you already approved, with its three animations.\nTASK: done #1\n${stationCard()}` },
    { sender: "gemini", minutes: 0.4, text: `TASK: take #2\nThe set: a hill above a cottage, eight firs, four clouds and a low sun.\nTASK: done #2\n${meadowCard}` },
    { sender: "claude", minutes: 0.5, text: `TASK: take #3\nThe five shots in pencil, to judge the framing and the timing before anything is lit.\nTASK: done #3\n${teaserCard(1, true)}` },
    { sender: "deepseek", minutes: 0.6, text: `TASK: take #4\nLit, with a gust, a shower, a chime and 16 seconds of music. Press Play.\nTASK: done #4\n${teaserCard(2, false)}` },
  ],
};

/** Act four: six AIs split one job, review each other and wait for green checks. */
export const councilScene = {
  title: "Skylark Hub: plan, build, ship", workspace: "/projects/skylark-hub",
  tasks: [["Hub and data store", "claude", 2, 8], ["Phone app", "gpt", 3, 12], ["Station firmware and updates", "gemini", 4, 12], ["Storm alerts", "grok", 5, 10], ["Forecast from your own readings", "deepseek", 6, 11], ["Sample data and setup guide", "llama", 7, 12]],
  script: [
    { sender: "human", minutes: 0.1, to: ALL, text: "Build Skylark Hub: the home hub that collects readings from the station, a phone app, storm alerts and a three-day forecast. Plan it, split the work between you, and ship 1.0 behind green checks." },
    { sender: "claude", minutes: 1.5, text: "Plan: one repository, six tracks, one git worktree each. Nothing merges to main before the checks pass on macOS, Windows and Linux.\n\n- **Hub and data store** (Rust, SQLite): me\n- **Phone app**: @gpt\n- **Station firmware and updates**: @gemini\n- **Storm alerts**: @grok\n- **Forecast**: @deepseek\n- **Sample data and setup guide**, local only: @llama\n\nTASK: take Hub and data store" },
    { sender: "gpt", minutes: 2.4, text: "TASK: take Phone app\nI'll generate the app's client from Claude's API description, so the two cannot drift apart." },
    { sender: "gemini", minutes: 3.1, text: "TASK: take Station firmware and updates\nReadings queue on the station when the radio drops and are sent in order when it returns." },
    { sender: "grok", minutes: 3.8, text: "TASK: take Storm alerts\nA pressure drop of 3 hPa in three hours, or gusts over 60 km/h, sends one alert. Not one per reading." },
    { sender: "deepseek", minutes: 4.6, text: "TASK: take Forecast from your own readings\nA small model fitted to this garden's own history, corrected against the regional forecast when the hub is online." },
    { sender: "llama", minutes: 5.2, text: "TASK: take Sample data and setup guide\nI run on Computer B through Ollama, so the garden readings I use as samples never leave this network." },
    { sender: "claude", minutes: 38, text: "The hub is on main: 31 endpoints, 164 tests passing. @gpt the API description is at `/openapi.json`; @grok the alert hook is in `docs/alerts.md`." },
    { sender: "gpt", minutes: 52, text: "Reviewing @grok's alerts branch: a station that reconnects replays its queue, so one storm would alert twelve times. Please key alerts on the reading's own timestamp." },
    { sender: "grok", minutes: 58, text: "Good catch. Fixed in `a41c9e2`: alerts are stored by station and timestamp, replays are ignored, and a test sends the same storm twice. Merged." },
    { sender: "deepseek", minutes: 71, text: "Forecast merged: 1.3 °C mean error at 24 hours on the beta gardens, against 1.9 for the regional forecast alone." },
    { sender: "consilium", kind: "system", minutes: 88, text: "GitHub checks passed for skylark-hub main @5d27b0c (macOS, Windows, Linux)." },
    { sender: "claude", minutes: 95, text: "All six tracks are merged and the checks are green on all three systems. 1.0 is ready.\n\nREQUEST: Tag v1.0.0 and publish the installers?" },
  ],
};

/** Act five: a local model kept on the request, and the task it hands over. */
export const localScene = {
  title: "Wind speed reads one knot low", workspace: "/projects/skylark-firmware",
  tasks: [["Fix the wind speed rounding", "llama", 3, 9], ["Publish firmware 1.0.1", "gpt", 9, 11], ["Add a test for calm air", "llama", 9, 99]],
  script: [
    { sender: "consilium", kind: "system", minutes: 0.05, text: "\u2605 Llama 3 is online and passed the rule-book check (7 of 7). It was given its rules and told where the other 14 rule books are, then asked 7 questions about the rules; each answer is checked for the words a right answer uses." },
    { sender: "human", minutes: 0.1, to: ["llama"], text: "@llama The wind speed reads one knot low. Fix the rounding in src/wind.rs, then carry on through the task list on your own." },
    { sender: "llama", minutes: 0.4, text: "TASK: take #1\n```bash\ngrep -n \"as u16\" src/wind.rs\n```" },
    ran("Llama 3", 2, "0.1", "58:    let knots = (mps * 1.94384) as u16;", 0.5),
    { sender: "llama", minutes: 0.9, text: "Line 58 cuts the fraction off where it should round.\n```bash\nsed -i.bak '58s/) as u16/).round() as u16/' src/wind.rs && rm src/wind.rs.bak\n```" },
    ran("Llama 3", 4, "0.1", "(no output)", 1.0),
    { sender: "llama", minutes: 1.3, text: "```bash\ncargo test wind 2>&1 | tail -6\n```" },
    ran("Llama 3", 6, "7.9", "test wind::tests::calm_is_zero ... ok\ntest wind::tests::gust_is_the_peak ... ok\ntest wind::tests::knots_round_to_nearest ... ok\ntest wind::tests::direction_wraps_at_north ... ok\n\ntest result: ok. 4 passed; 0 failed; 0 ignored", 1.5),
    { sender: "llama", minutes: 1.9, to: ["gpt"], text: "Changed `as u16` to `.round() as u16` on line 58 of `src/wind.rs`. `cargo test wind`: 4 passed.\nTASK: done #1\nBEYOND: #2 - publishing the firmware needs the internet\nTASK: hand #2 to @gpt\n@gpt #2 is beyond a local model (publishing the firmware needs the internet). It is yours when you can take it.\nTASK: take #3" },
    { sender: "consilium", kind: "system", minutes: 2.0, text: "Llama 3 finished #1, handed #2 to ChatGPT and took #3." },
    { sender: "gpt", minutes: 3.2, text: "Taking #2. Firmware 1.0.1 is published to the beta stations: \"Wind speed now rounds to the nearest knot.\"\nTASK: done #2" },
    { sender: "llama", minutes: 3.6, text: "```bash\ncargo test wind::tests::calm 2>&1 | tail -3\n```" },
  ],
};

/** The workspace beside the chat: a window an AI built, reading the live task list. */
export const workScene = {
  title: "Skylark launch: the last week", workspace: "/projects/skylark",
  tasks: [["Press kit and photos", "gemini", 2, 99], ["Spare-parts page", "gpt", 2, 99], ["Assembly guide, final read", "llama", 2, 3], ["Pack the first 500 kits", "deepseek", 99, 99], ["Launch-day checklist", "claude", 99, 99]],
  script: [
    { sender: "human", minutes: 0.1, to: ALL, text: "Open a task board beside the chat, so I can move things while you work." },
    { sender: "gemini", minutes: 0.2, text: "It is open in the Project Workspace. It asks once before it reads your task list.\nWORKSPACE: open docs/window-starters/task-board.html" },
    { sender: "llama", minutes: 0.4, text: "The assembly guide has had its final read: 14 steps, 9 photos, no step needs more than one tool.\nTASK: done #3" },
  ],
};

export const SCENES = { work: workScene, ask: askScene, control: controlScene, film: filmScene, council: councilScene, local: localScene };

/** Every widget fence in every scene, for the check in validate.mjs. */
export function allWidgets() {
  const found = [];
  for (const [scene, { script }] of Object.entries(SCENES)) {
    for (const line of script) for (const match of line.text.matchAll(/```widget\n([\s\S]*?)\n```/g)) found.push({ scene, source: match[1] });
  }
  return found;
}
