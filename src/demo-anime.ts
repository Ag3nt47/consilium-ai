// The characters, sets and shots of the anime demo, "A Star for the Lighthouse": an original
// short about a girl who keeps a lighthouse, her brother out at sea, and a small star that has
// forgotten how to shine. Everything here is the plain data of `model` and `film` widgets
// (docs/GENERATIVE_WIDGETS.md): shapes, joints, faces, keys, shots, sounds.
// Metres, Y up. A character faces +Z and its left hand is at +X. Each part's point is its joint.

type Part = Record<string, unknown>;
type Vec = [number, number, number];
type Pose = Record<string, Vec>;
const r3 = (value: number) => Math.round(value * 1000) / 1000;
const v3 = (...at: number[]) => at.map(r3);

// ---- People -------------------------------------------------------------------------------------

/** The middle of the skull, from the head's joint, and its size: hair is laid on this. */
const SKULL = { y: 0.232, z: -0.012, rx: 0.184, ry: 0.186, rz: 0.188 };
/** A place on the skull: `around` from the front towards the character's left, `up` from the ears to the crown, both in degrees. */
function onSkull(around: number, up: number, lift = 1): Vec {
  const a = (around * Math.PI) / 180, e = (up * Math.PI) / 180;
  return [Math.sin(a) * Math.cos(e) * SKULL.rx * lift, SKULL.y + Math.sin(e) * SKULL.ry * lift, SKULL.z + Math.cos(a) * Math.cos(e) * SKULL.rz * lift];
}
/** One lock of hair, from the crown down the skull to a point. Each place is `[around, up, lift, width]`. */
function lock(name: string, color: string, places: [number, number, number, number][], thick = 0.022): Part {
  const a = (places[0][0] * Math.PI) / 180;
  return {
    name, parent: "head", shape: "loft", color, roughness: 0.3, side: v3(Math.cos(a), 0, -Math.sin(a)),
    path: places.map(([around, up, lift, width], index) => [...v3(...onSkull(around, up, lift)), r3(width), r3(index === places.length - 1 ? 0.004 : Math.min(width, thick))]),
  };
}

interface Look {
  skin: string; hair: string; hairDark: string; eyes: string; glint: string; lines: string;
  coat: string; coatDark: string; trim: string; scarf: string; legs: string; boots: string; boot2: string;
  tall: number; style: "bob" | "short"; freckles?: boolean; shape: string; blush: string;
}

/** A person: joints from the hips up, a coat, a head with a drawn face, and hair laid lock by lock. */
function person(look: Look): Part[] {
  const cloth = { roughness: 0.8 };
  const k = look.tall;
  const limb = (name: string, id: string, parent: string, position: number[], path: number[][], color: string, extra: Part = {}): Part => ({ name, id, parent, position: v3(...position), shape: "loft", path: path.map((point) => v3(...point)), color, ...cloth, ...extra });
  const parts: Part[] = [
    // The hips carry everything; the coat hangs from the chest and flares over the legs.
    { name: "Hips", id: "hips", position: [0, r3(0.53 * k), 0], shape: "loft", path: [[0, -0.07, 0, 0.095, 0.075], [0, 0.03, 0, 0.1, 0.078], [0, 0.1, 0, 0.09, 0.072]], color: look.legs, ...cloth },
    { name: "Coat skirt", id: "skirt", parent: "hips", position: [0, 0.09, 0], shape: "lathe", profile: [[0.164, -0.224], [0.172, -0.222], [0.166, -0.2], [0.146, -0.14], [0.122, -0.07], [0.102, -0.01], [0.094, 0.02]].map(([radius, y]) => v3(radius, y)), scale: [1, 1, 0.84], color: look.coat, ...cloth },
    limb("Coat", "chest", "hips", [0, 0.09, 0], [[0, -0.03, 0, 0.09, 0.076], [0, 0.05, 0, 0.09, 0.078], [0, 0.13, 0.002, 0.098, 0.082], [0, 0.19, 0.002, 0.096, 0.078], [0, 0.24, 0, 0.072, 0.062], [0, 0.27, 0, 0.046, 0.046]], look.coat),
    { name: "Belt", id: "belt", parent: "chest", position: [0, -0.012, 0], shape: "torus", radius: 0.092, tube: 0.012, rotation: [90, 0, 0], scale: [1, 0.85, 1], color: look.coatDark, ...cloth },
    { name: "Coat front", parent: "chest", shape: "loft", side: [1, 0, 0], path: [v3(0, 0.225, 0.072, 0.011, 0.007), v3(0, 0.19, 0.08, 0.012, 0.007), v3(0, 0.13, 0.085, 0.012, 0.007), v3(0, 0.02, 0.08, 0.012, 0.007), v3(0, -0.07, 0.104, 0.013, 0.007), v3(0, -0.205, 0.144, 0.014, 0.007)], color: look.coatDark, ...cloth },
    ...[0.17, 0.09, -0.075].map((y, n): Part => ({ name: `Button ${n + 1}`, parent: "chest", position: v3(0.032, y, [0.077, 0.079, 0.1][n]), shape: "sphere", radius: 0.0105, scale: [1, 1, 0.55], color: look.trim, roughness: 0.25 })),
    limb("Neck", "neck", "chest", [0, 0.255, 0], [[0, 0, 0, 0.036, 0.036], [0, 0.07, 0.006, 0.034, 0.034]], look.skin),
    // The scarf goes twice round and hangs behind the shoulder.
    { name: "Scarf", id: "scarf", parent: "chest", position: [0, 0.268, 0.004], shape: "torus", radius: 0.062, tube: 0.031, rotation: [82, 0, 0], scale: [1.08, 0.96, 0.92], color: look.scarf, ...cloth },
    { name: "Scarf fold", parent: "scarf", position: [0.004, 0.006, -0.026], shape: "torus", radius: 0.054, tube: 0.026, rotation: [8, 10, 0], color: look.scarf, ...cloth },
    { name: "Scarf tail", id: "scarf-tail", parent: "chest", position: [0.05, 0.255, -0.06], rotation: [18, 0, 6], shape: "loft", side: [1, 0, 0], path: [v3(0, 0.01, 0, 0.026, 0.014), v3(0.006, -0.06, -0.012, 0.033, 0.012), v3(0.004, -0.13, -0.014, 0.036, 0.011), v3(0.012, -0.19, -0.02, 0.036, 0.01)], color: look.scarf, ...cloth },
    // The head's joint is under the chin's back, so a nod turns the face and not only the skull.
    {
      name: "Head", id: "head", parent: "neck", position: [0, 0.068, 0.004], shape: "loft", level: true, color: look.skin, roughness: 0.9,
      path: [[0, 0.004, 0.092, 0.022, 0.018], [0, 0.009, 0.079, 0.047, 0.04], [0, 0.021, 0.063, 0.078, 0.066], [0, 0.04, 0.045, 0.106, 0.093], [0, 0.07, 0.026, 0.135, 0.121], [0, 0.11, 0.012, 0.157, 0.145], [0, 0.15, 0.004, 0.168, 0.158], [0, 0.19, 0, 0.172, 0.166], [0, 0.24, -0.006, 0.172, 0.172], [0, 0.305, -0.01, 0.155, 0.16], [0, 0.36, -0.012, 0.11, 0.115], [0, 0.39, -0.012, 0.05, 0.05]],
      face: { eyes: look.eyes, glint: look.glint, lines: look.lines, brows: look.hairDark, blush: look.blush, shape: look.shape, height: 0.36, gap: 0.435, size: 0.95, mouth: 0.49, brow: 1, freckles: look.freckles === true },
    },
    ...[1, -1].map((side): Part => ({ name: `Ear ${side > 0 ? "L" : "R"}`, parent: "head", position: v3(side * 0.163, 0.125, -0.012), rotation: [0, side * 18, side * -8], shape: "sphere", radius: 0.034, scale: [0.42, 1.05, 0.72], color: look.skin, roughness: 0.9 })),
  ];
  for (const side of [1, -1]) {
    const s = side > 0 ? "l" : "r", S = s.toUpperCase();
    parts.push(
      limb(`Upper arm ${S}`, `arm-${s}`, "chest", [side * 0.086, 0.2, 0], [[0, 0.0, 0, 0.04], [0, -0.05, 0, 0.04], [0, -0.115, 0, 0.038], [0, -0.14, 0, 0.038]], look.coat, { rotation: [0, 0, side * 14] }),
      limb(`Forearm ${S}`, `fore-${s}`, `arm-${s}`, [0, -0.135, 0], [[0, 0.005, 0, 0.038], [0, -0.05, 0, 0.041], [0, -0.1, 0, 0.047], [0, -0.108, 0, 0.044]], look.coat),
      { name: `Cuff ${S}`, parent: `fore-${s}`, position: [0, -0.108, 0], shape: "torus", radius: 0.046, tube: 0.012, rotation: [90, 0, 0], color: look.coatDark, ...cloth },
      // A hand is a palm, a mitten of fingers and a thumb: enough to hold, point and wave.
      { name: `Hand ${S}`, id: `hand-${s}`, parent: `fore-${s}`, position: [0, -0.125, 0], shape: "loft", side: [0, 0, 1], path: [v3(0, 0.012, 0, 0.022, 0.018), v3(0, -0.016, 0, 0.031, 0.02), v3(0, -0.044, 0.002, 0.032, 0.018), v3(0, -0.07, 0.006, 0.022, 0.013)], color: look.skin, roughness: 0.9 },
      { name: `Thumb ${S}`, parent: `hand-${s}`, position: v3(0, -0.018, 0.024), rotation: [-38, 0, 0], shape: "capsule", radius: 0.0095, height: 0.024, offset: [0, -0.012, 0], color: look.skin, roughness: 0.9 },
      limb(`Thigh ${S}`, `leg-${s}`, "hips", [side * 0.056, -0.03, 0], [[0, 0.02, 0, 0.056], [0, -0.09, 0, 0.05], [0, (-0.2 * k), 0, 0.043]], look.legs),
      limb(`Shin ${S}`, `shin-${s}`, `leg-${s}`, [0, -0.2 * k, 0], [[0, 0.01, 0, 0.043], [0, -0.06, -0.003, 0.043], [0, -0.13 * k, 0, 0.036], [0, -0.2 * k, 0, 0.034]], look.legs),
      limb(`Boot ${S}`, `boot-${s}`, `shin-${s}`, [0, -0.1 * k, 0], [[0, 0.03, 0, 0.055], [0, -0.05, 0, 0.05], [0, -0.13 * k, 0.004, 0.05]], look.boots),
      { name: `Boot top ${S}`, parent: `boot-${s}`, position: [0, 0.028, 0], shape: "torus", radius: 0.05, tube: 0.011, rotation: [90, 0, 0], color: look.boot2, ...cloth },
      { name: `Foot ${S}`, id: `foot-${s}`, parent: `shin-${s}`, position: v3(0, -0.243 * k, 0), shape: "loft", side: [1, 0, 0], path: [v3(0, 0.02, -0.032, 0.036, 0.03), v3(0, 0.018, 0.02, 0.043, 0.034), v3(0, 0.012, 0.07, 0.046, 0.028), v3(0, 0.008, 0.102, 0.036, 0.02)], color: look.boots, roughness: 0.5 },
    );
  }
  const h = look.hair, d = look.hairDark;
  parts.push({ name: "Hair", id: "hair", parent: "head", position: v3(0, SKULL.y + 0.006, SKULL.z - 0.014), shape: "sphere", radius: 0.188, scale: v3(1, 1.0, 1.0), color: h, roughness: 0.3 });
  if (look.style === "bob") {
    // A fringe swept to one side, long locks by the cheeks, and a bob that flicks out at the nape.
    const fringe: [number, number, number, number, number][] = [[-56, -66, -16, 0.04, 1.08], [-38, -47, -8, 0.05, 1.1], [-15, -29, -5, 0.052, 1.12], [6, -7, -13, 0.05, 1.13], [26, 18, -3, 0.054, 1.12], [45, 42, -7, 0.046, 1.1], [60, 61, -14, 0.04, 1.08]];
    fringe.forEach(([root, tip, low, width, lift], n) => parts.push(lock(`Fringe ${n + 1}`, h, [[root * 0.5, 74, 1.04, 0.034], [root * 0.82, 50, lift, width], [(root + tip) / 2, 22, lift + 0.03, width * 0.86], [tip, low, lift + 0.01, 0.005]])));
    for (const side of [1, -1]) {
      parts.push(lock(`Side lock ${side > 0 ? "L" : "R"}`, h, [[side * 62, 58, 1.05, 0.03], [side * 74, 20, 1.09, 0.036], [side * 72, -24, 1.1, 0.032], [side * 66, -60, 1.28, 0.005]], 0.026));
      parts.push(lock(`Side lock back ${side > 0 ? "L" : "R"}`, d, [[side * 88, 48, 1.05, 0.036], [side * 100, 8, 1.09, 0.046], [side * 102, -34, 1.14, 0.04], [side * 94, -66, 1.36, 0.006]], 0.03));
    }
    [-150, -120, 180, 150, 120].forEach((around, n) => parts.push(lock(`Back ${n + 1}`, n % 2 ? d : h, [[around, 52, 1.05, 0.05], [around, 6, 1.1, 0.064], [around, -34, 1.17, 0.056], [around * 0.985, -58, 1.42, 0.008]], 0.036)));
    // Two hairs that never lie down.
    parts.push(lock("Stray 1", h, [[10, 82, 1.0, 0.012], [40, 84, 1.2, 0.012], [70, 74, 1.4, 0.003]], 0.01), lock("Stray 2", h, [[-10, 84, 1.0, 0.01], [-60, 86, 1.16, 0.01], [-80, 80, 1.3, 0.003]], 0.009));
    // A clip in the shape of a small star.
    parts.push({ name: "Hair clip", parent: "head", position: v3(...onSkull(50, 34, 1.24)), rotation: [-20, 50, 12], shape: "extrude", outline: starShape(0.03, 0.014), depth: 0.008, color: look.trim, roughness: 0.25 });
  } else {
    const fringe: [number, number, number, number, number][] = [[-60, -76, 12, 0.036, 1.1], [-36, -56, 14, 0.044, 1.13], [-10, -34, 16, 0.046, 1.16], [16, -6, 20, 0.046, 1.17], [38, 26, 17, 0.044, 1.15], [58, 56, 12, 0.038, 1.11]];
    fringe.forEach(([root, tip, low, width, lift], n) => parts.push(lock(`Fringe ${n + 1}`, h, [[root * 0.5, 76, 1.05, 0.032], [root * 0.8, 54, lift + 0.03, width], [(root + tip) / 2, 34, lift + 0.05, width * 0.8], [tip, low, lift, 0.005]])));
    for (const side of [1, -1]) parts.push(lock(`Sideburn ${side > 0 ? "L" : "R"}`, h, [[side * 70, 56, 1.05, 0.034], [side * 82, 18, 1.09, 0.036], [side * 82, -18, 1.1, 0.005]]));
    // Short at the back, in spikes that all blow the same way.
    [[180, 20], [150, 8], [-150, 8], [122, 4], [-122, 4], [180, 58], [140, 50], [-140, 50], [96, 44], [-96, 44]].forEach(([around, up], n) => parts.push(lock(`Back ${n + 1}`, n % 3 ? h : d, [[around, up + 26, 1.0, 0.046], [around, up, 1.13, 0.056], [around * 0.97, up - 22, 1.26, 0.006]], 0.034)));
    [[0, 80, 26], [40, 78, 24], [-42, 78, 24]].forEach(([around, up, reach], n) => parts.push(lock(`Crown ${n + 1}`, h, [[around, up, 0.98, 0.04], [around + 14, up - 6, 1.16, 0.036], [around + reach, up - 14, 1.32, 0.005]], 0.03)));
  }
  return parts;
}

function starShape(outer: number, inner: number, turn = 0): number[][] {
  return Array.from({ length: 10 }, (_, n) => { const a = (n * Math.PI) / 5 + Math.PI / 2 + turn, r = n % 2 ? inner : outer; return v3(Math.cos(a) * r, Math.sin(a) * r); });
}

const EMI: Look = {
  skin: "#fbdcc6", hair: "#c4573b", hairDark: "#93392c", eyes: "#1f8f86", glint: "#7df0c4", lines: "#3a1820", blush: "#ff8f86",
  coat: "#f3b42f", coatDark: "#d08a1c", trim: "#fff0b8", scarf: "#e8f1f4", legs: "#34406b", boots: "#d5483f", boot2: "#f4e4d4", tall: 1, style: "bob", shape: "round", freckles: true,
};
const TAKU: Look = {
  skin: "#efc7a8", hair: "#2f3a63", hairDark: "#212a4a", eyes: "#b0692a", glint: "#ffd27a", lines: "#1c1a30", blush: "#f0846e",
  coat: "#2f7fae", coatDark: "#1f5c86", trim: "#ffd98a", scarf: "#f2694a", legs: "#3a3a4c", boots: "#5a4336", boot2: "#cbb69a", tall: 1.16, style: "short", shape: "sharp",
};

// ---- Movement -----------------------------------------------------------------------------------

type Turns = Record<string, number[][]>;
/** A movement: turns in degrees for each joint, and places for the few that travel. */
function clip(id: string, name: string, duration: number, turns: Turns, places: Turns = {}, options: Part = {}): Part {
  const parts = [...new Set([...Object.keys(turns), ...Object.keys(places)])];
  return { id, name, duration, ease: true, ...options, tracks: parts.map((part) => ({ part, ...(turns[part] ? { rotation: turns[part] } : {}), ...(places[part] ? { position: places[part] } : {}) })) };
}
/** One pose, breathing: everyone who stands still is still alive. */
function held(id: string, name: string, pose: Pose, breath = 1.6, length = 3.2): Part {
  const turns: Turns = {};
  for (const [joint, [x, y, z]] of Object.entries(pose)) turns[joint] = [[0, x, y, z], [length, x, y, z]];
  const sway: Pose = { chest: [breath, 0, 0], head: [-breath * 0.8, 0, 0], "arm-l": [0, 0, breath * 1.1], "arm-r": [0, 0, -breath * 1.1], "scarf-tail": [breath * 3, 0, breath * 2] };
  const rest: Pose = { chest: [0, 0, 0], head: [0, 0, 0], "arm-l": [0, 0, 12], "arm-r": [0, 0, -12], "scarf-tail": [18, 0, 6] };
  for (const [joint, by] of Object.entries(sway)) {
    const at = pose[joint] ?? rest[joint];
    turns[joint] = [[0, ...at], [length / 2, ...at.map((n, k) => r3(n + by[k]))], [length, ...at]];
  }
  return clip(id, name, length, turns);
}
/** A step or a stride: legs and arms swing against each other. */
function gait(id: string, name: string, length: number, swing: number, knee: number, elbow: number, lean: number, rise: number, hips: number): Part {
  const h = length / 2, q = length / 4;
  const leg = (first: number): number[][] => [[0, -swing * first, 0, 0], [h, swing * first, 0, 0], [length, -swing * first, 0, 0]];
  const shin = (first: boolean): number[][] => first ? [[0, 4, 0, 0], [q, 8, 0, 0], [h, knee * 0.4, 0, 0], [r3(h + q), knee, 0, 0], [length, 4, 0, 0]] : [[0, knee * 0.4, 0, 0], [q, knee, 0, 0], [h, 4, 0, 0], [r3(h + q), 8, 0, 0], [length, knee * 0.4, 0, 0]];
  const arm = (first: number, z: number): number[][] => [[0, swing * 0.9 * first, 0, z], [h, -swing * 0.9 * first, 0, z], [length, swing * 0.9 * first, 0, z]];
  return clip(id, name, length, {
    "leg-l": leg(1), "leg-r": leg(-1), "shin-l": shin(true), "shin-r": shin(false),
    "arm-l": arm(1, 13), "arm-r": arm(-1, -13), "fore-l": [[0, elbow, 0, 0], [length, elbow, 0, 0]], "fore-r": [[0, elbow, 0, 0], [length, elbow, 0, 0]],
    chest: [[0, lean, 5, 0], [h, lean, -5, 0], [length, lean, 5, 0]], head: [[0, -lean * 0.8, -4, 0], [h, -lean * 0.8, 4, 0], [length, -lean * 0.8, -4, 0]],
    "scarf-tail": [[0, 30 + lean, 0, 12], [q, 44 + lean, 0, 0], [h, 30 + lean, 0, -12], [r3(h + q), 44 + lean, 0, 0], [length, 30 + lean, 0, 12]],
  }, { hips: [[0, 0, hips, 0], [q, 0, r3(hips + rise), 0], [h, 0, hips, 0], [r3(h + q), 0, r3(hips + rise), 0], [length, 0, hips, 0]] });
}

function personMoves(k: number, wanted: string[]): Part[] {
  const hips = r3(0.53 * k);
  const kneel: Pose = { "leg-l": [-92, 0, 4], "shin-l": [96, 0, 0], "leg-r": [8, 0, -4], "shin-r": [88, 0, 0], "foot-r": [38, 0, 0] };
  const down = (moves: Part): Part => ({ ...moves, tracks: [...(moves.tracks as Part[]).filter((track) => track.part !== "hips"), { part: "hips", position: [[0, 0, r3(hips - 0.2 * k), 0]] }] });
  return [
    held("stand", "Stand", { "arm-l": [2, 0, 12], "arm-r": [2, 0, -12], "fore-l": [-12, 0, 0], "fore-r": [-12, 0, 0] }),
    gait("walk", "Walk", 0.8, 24, 46, -24, 3, 0.018, hips),
    gait("run", "Run", 0.52, 46, 92, -82, 14, 0.05, hips),
    held("clasp", "Hands to her chest", { chest: [4, 0, 0], head: [2, 0, 4], "arm-l": [-38, 0, 6], "arm-r": [-38, 0, -6], "fore-l": [-86, -34, 0], "fore-r": [-86, 34, 0], "hand-l": [-10, 0, 0], "hand-r": [-10, 0, 0] }, 2),
    held("hold", "Hold something small", { chest: [-2, 0, 0], head: [16, 0, 0], "arm-l": [-34, 0, 10], "arm-r": [-34, 0, -10], "fore-l": [-62, -30, 0], "fore-r": [-62, 30, 0], "hand-l": [-20, 0, 20], "hand-r": [-20, 0, -20] }),
    held("lookout", "Look out, a hand on the glass", { chest: [6, 0, 0], head: [-4, 0, 0], "arm-l": [-82, 0, 16], "arm-r": [-6, 0, -12], "fore-l": [-34, 0, 0], "fore-r": [-16, 0, 0], "hand-l": [-52, 0, 0], "leg-r": [6, 0, 0], "shin-r": [6, 0, 0] }),
    down(held("offer", "Kneel, hands held out", { ...kneel, chest: [14, 0, 0], head: [6, 0, 0], "arm-l": [-56, 0, 4], "arm-r": [-56, 0, -4], "fore-l": [-26, -22, 0], "fore-r": [-26, 22, 0], "hand-l": [-28, 60, 0], "hand-r": [-28, -60, 0] })),
    down(held("weep", "Sink down", { ...kneel, "leg-l": [-70, 0, 3], "shin-l": [118, 0, 0], "leg-r": [-70, 0, -3], "shin-r": [118, 0, 0], chest: [15, 0, 0], head: [6, 0, 0], "arm-l": [-34, 0, 4], "arm-r": [-34, 0, -4], "fore-l": [-40, -20, 0], "fore-r": [-40, 20, 0] }, 4, 1.6)),
    clip("pull", "Pull the lever", 1.2, {
      chest: [[0, 16, 0, 0], [0.5, -10, 0, 0], [0.75, -7, 0, 0], [1.2, 16, 0, 0]], head: [[0, -6, 0, 0], [0.5, 12, 0, 0], [1.2, -6, 0, 0]],
      "arm-l": [[0, -84, 0, 4], [0.5, -52, 0, 6], [1.2, -84, 0, 4]], "arm-r": [[0, -84, 0, -4], [0.5, -52, 0, -6], [1.2, -84, 0, -4]],
      "fore-l": [[0, -12, -12, 0], [0.5, -74, -14, 0], [1.2, -12, -12, 0]], "fore-r": [[0, -12, 12, 0], [0.5, -74, 14, 0], [1.2, -12, 12, 0]],
      "leg-l": [[0, -20, 0, 2], [1.2, -20, 0, 2]], "shin-l": [[0, 22, 0, 0], [1.2, 22, 0, 0]], "leg-r": [[0, 16, 0, -2], [1.2, 16, 0, -2]], "shin-r": [[0, 10, 0, 0], [1.2, 10, 0, 0]],
    }),
    clip("start", "Start in fright", 0.5, {
      chest: [[0, 0, 0, 0], [0.12, -12, 0, 0], [0.5, -7, 0, 0]], head: [[0, 0, 0, 0], [0.12, -8, 0, 0], [0.5, -2, 0, 0]],
      "arm-l": [[0, 0, 0, 12], [0.12, -40, 0, 40], [0.5, -34, 0, 22]], "arm-r": [[0, 0, 0, -12], [0.12, -40, 0, -40], [0.5, -34, 0, -22]],
      "fore-l": [[0, -12, 0, 0], [0.12, -96, -10, 0], [0.5, -98, -20, 0]], "fore-r": [[0, -12, 0, 0], [0.12, -96, 10, 0], [0.5, -98, 20, 0]],
    }, {}, { loop: false }),
    clip("wave", "Wave", 0.7, {
      chest: [[0, 0, 0, -3], [0.35, 0, 0, -6], [0.7, 0, 0, -3]], head: [[0, -6, 0, 5], [0.35, -6, 0, 2], [0.7, -6, 0, 5]], "arm-l": [[0, 0, 0, 148], [0.35, 0, 0, 136], [0.7, 0, 0, 148]], "fore-l": [[0, 0, 0, 30], [0.35, 0, 0, -22], [0.7, 0, 0, 30]],
      "arm-r": [[0, 4, 0, -14], [0.7, 4, 0, -14]], "fore-r": [[0, -16, 0, 0], [0.7, -16, 0, 0]], "scarf-tail": [[0, 30, 0, 10], [0.35, 24, 0, -4], [0.7, 30, 0, 10]],
    }),
    clip("cheer", "Jump for joy", 0.8, {
      "arm-l": [[0, -20, 0, 40], [0.3, -10, 0, 156], [0.55, -10, 0, 150], [0.8, -20, 0, 40]], "arm-r": [[0, -20, 0, -40], [0.3, -10, 0, -156], [0.55, -10, 0, -150], [0.8, -20, 0, -40]],
      "leg-l": [[0, -30, 0, 0], [0.18, 0, 0, 4], [0.4, -34, 0, 6], [0.62, 0, 0, 4], [0.8, -30, 0, 0]], "shin-l": [[0, 52, 0, 0], [0.18, 0, 0, 0], [0.4, 74, 0, 0], [0.62, 6, 0, 0], [0.8, 52, 0, 0]],
      "leg-r": [[0, -30, 0, 0], [0.18, 0, 0, -4], [0.4, 10, 0, -6], [0.62, 0, 0, -4], [0.8, -30, 0, 0]], "shin-r": [[0, 52, 0, 0], [0.18, 0, 0, 0], [0.4, 60, 0, 0], [0.62, 6, 0, 0], [0.8, 52, 0, 0]],
      head: [[0, 4, 0, 0], [0.4, -12, 0, 0], [0.8, 4, 0, 0]], "scarf-tail": [[0, 20, 0, 0], [0.4, 70, 0, 0], [0.8, 20, 0, 0]],
    }, { hips: [[0, 0, r3(hips - 0.05), 0], [0.18, 0, hips, 0], [0.4, 0, r3(hips + 0.2), 0], [0.62, 0, hips, 0], [0.8, 0, r3(hips - 0.05), 0]] }),
    held("steer", "Hold the tiller", { hips: [0, 0, 0], chest: [10, -12, 0], head: [-8, 10, 0], "arm-l": [-30, 0, 26], "arm-r": [-58, 0, -14], "fore-l": [-46, 0, 0], "fore-r": [-20, 0, 0], "leg-l": [-16, 0, 8], "shin-l": [24, 0, 0], "leg-r": [12, 0, -10], "shin-r": [14, 0, 0], "scarf-tail": [64, 0, 20] }, 5, 1.1),
    held("shield", "Look for the light", { chest: [4, 0, 0], head: [-10, 0, 0], "arm-l": [-128, 0, -8], "fore-l": [-58, -48, 0], "hand-l": [0, 40, 0], "arm-r": [-10, 0, -20], "fore-r": [-26, 0, 0], "leg-l": [-10, 0, 6], "shin-l": [16, 0, 0], "leg-r": [10, 0, -8], "shin-r": [8, 0, 0], "scarf-tail": [64, 0, 20] }, 4, 1.2),
    held("welcome", "Arms open", { chest: [8, 0, 0], head: [4, 0, 6], "arm-l": [-62, 0, 46], "arm-r": [-62, 0, -46], "fore-l": [-22, 0, 0], "fore-r": [-22, 0, 0] }),
    held("hug", "Hold tight", { chest: [8, 0, 0], head: [6, 14, 10], "arm-l": [-74, 0, 22], "arm-r": [-66, 0, -22], "fore-l": [-34, -64, 0], "fore-r": [-40, 64, 0] }),
  ].filter((move) => wanted.includes(move.id as string));
}

// ---- Pico ---------------------------------------------------------------------------------------

/** A fallen star: a round body whose five points are a tuft, two arms and two legs. All of it glows, or does not. */
function pico(): Part[] {
  const gold = "#ffc53d", pale = "#fff3b8";
  const point = (id: string, name: string, position: number[], rotation: number[], long: number, wide: number): Part => ({
    name, id, parent: "body", position: v3(...position), rotation, shape: "loft", side: [1, 0, 0], color: gold, glow: true, roughness: 0.9,
    path: [v3(0, -0.02, 0, wide, wide * 0.86), v3(0, long * 0.35, 0, wide * 0.72, wide * 0.64), v3(0, long * 0.74, 0, wide * 0.36, wide * 0.34), v3(0, long, 0, wide * 0.13, wide * 0.13)],
  });
  return [
    { name: "Body", id: "body", position: [0, 0.128, 0], shape: "sphere", radius: 0.092, scale: [1.04, 0.98, 0.86], color: gold, glow: true, roughness: 0.9,
      face: { eyes: "#4a2f6b", glint: "#b98cff", lines: "#4a2433", blush: "#ff9d6e", shape: "bead", size: 1.7, gap: 0.4, height: 0.52, mouth: 0.34, brow: 1.7 } },
    { ...point("tuft", "Top point", [0, 0.062, 0], [0, 0, -6], 0.125, 0.058) },
    point("arm-l", "Left point", [0.07, 0.022, 0], [0, 0, -76], 0.098, 0.044),
    point("arm-r", "Right point", [-0.07, 0.022, 0], [0, 0, 76], 0.098, 0.044),
    point("leg-l", "Left foot", [0.042, -0.062, 0], [0, 0, -152], 0.068, 0.042),
    point("leg-r", "Right foot", [-0.042, -0.062, 0], [0, 0, 152], 0.068, 0.042),
    { name: "Tip", id: "tip", parent: "tuft", position: [0, 0.125, 0], shape: "sphere", radius: 0.011, color: pale, glow: true },
    // A light round him in three steps, drawn only while he shines.
{ name: "Light", parent: "body", position: [0, 0.01, -0.02], shape: "sphere", radius: 0.36, color: "#ffcf66", glow: true, opacity: 0.42, scenery: true },
    // What he leaves behind him when he flies; the other movements fold it away.
    { name: "Trail", id: "trail", parent: "body", position: [0, -0.02, 0], shape: "loft", path: [[0, 0, 0, 0.1, 0.09], [0, -0.7, 0, 0.07, 0.06], [0, -2.2, 0, 0.015, 0.015]], color: "#ffe39a", glow: true, opacity: 0.8, scenery: true },
  ];
}
const tuftUp = (x: number, z: number): number[] => [x, 0, z];
const picoMoves = (): Part[] => ([
  clip("idle", "Stand", 2.4, { tuft: [[0, ...tuftUp(0, -6)], [1.2, ...tuftUp(0, 4)], [2.4, ...tuftUp(0, -6)]], "arm-l": [[0, 0, 0, -82], [1.2, 0, 0, -74], [2.4, 0, 0, -82]], "arm-r": [[0, 0, 0, 82], [1.2, 0, 0, 74], [2.4, 0, 0, 82]] }, { body: [[0, 0, 0.128, 0], [1.2, 0, 0.133, 0], [2.4, 0, 0.128, 0]] }),
  clip("droop", "Droop", 3, { body: [[0, 10, 0, 0], [1.5, 13, 0, 0], [3, 10, 0, 0]], tuft: [[0, ...tuftUp(34, -28)], [1.5, ...tuftUp(40, -32)], [3, ...tuftUp(34, -28)]], "arm-l": [[0, 14, 0, -128], [1.5, 14, 0, -132], [3, 14, 0, -128]], "arm-r": [[0, 14, 0, 128], [1.5, 14, 0, 132], [3, 14, 0, 128]] }, { body: [[0, 0, 0.12, 0], [1.5, 0, 0.116, 0], [3, 0, 0.12, 0]] }),
  clip("lie", "Lie where he fell", 3, { body: [[0, -62, 20, 14], [1.5, -60, 20, 14], [3, -62, 20, 14]], tuft: [[0, ...tuftUp(12, -34)], [3, ...tuftUp(12, -34)]], "arm-l": [[0, 0, 0, -104], [3, 0, 0, -104]], "arm-r": [[0, 0, 0, 70], [3, 0, 0, 70]] }, { body: [[0, 0, 0.09, 0], [1.5, 0, 0.094, 0], [3, 0, 0.09, 0]] }),
  clip("brave", "Stand tall", 0.7, { body: [[0, 10, 0, 0], [0.25, 14, 0, 0], [0.45, -8, 0, 0], [0.7, -4, 0, 0]], tuft: [[0, ...tuftUp(34, -28)], [0.25, ...tuftUp(40, -30)], [0.45, ...tuftUp(-10, 8)], [0.7, ...tuftUp(0, 0)]], "arm-l": [[0, 14, 0, -128], [0.25, 14, 0, -134], [0.45, 0, 0, -50], [0.7, 0, 0, -60]], "arm-r": [[0, 14, 0, 128], [0.25, 14, 0, 134], [0.45, 0, 0, 50], [0.7, 0, 0, 60]] }, { body: [[0, 0, 0.12, 0], [0.25, 0, 0.112, 0], [0.45, 0, 0.142, 0], [0.7, 0, 0.13, 0]] }, { loop: false }),
  clip("fly", "Fly", 0.4, { body: [[0, 74, 0, 0], [0.2, 74, 8, 0], [0.4, 74, 0, 0]], "arm-l": [[0, 0, 0, -138], [0.4, 0, 0, -138]], "arm-r": [[0, 0, 0, 138], [0.4, 0, 0, 138]], "leg-l": [[0, 0, 0, -170], [0.4, 0, 0, -170]], "leg-r": [[0, 0, 0, 170], [0.4, 0, 0, 170]] }),
  clip("dance", "Dance", 0.8, { body: [[0, 0, 0, 12], [0.4, 0, 0, -12], [0.8, 0, 0, 12]], tuft: [[0, ...tuftUp(0, -22)], [0.4, ...tuftUp(0, 22)], [0.8, ...tuftUp(0, -22)]], "arm-l": [[0, 0, 0, -44], [0.4, 0, 0, -76], [0.8, 0, 0, -44]], "arm-r": [[0, 0, 0, 76], [0.4, 0, 0, 44], [0.8, 0, 0, 76]] }, { body: [[0, 0, 0.128, 0], [0.2, 0, 0.158, 0], [0.4, 0, 0.128, 0], [0.6, 0, 0.158, 0], [0.8, 0, 0.128, 0]] }),
] as Part[]).map((move) => ({ ...move, tracks: [...(move.tracks as Part[]), { part: "trail", scale: [[0, ...(move.id === "fly" ? [1, 1, 1] : [0.001, 0.001, 0.001])]] }] }));

// ---- Places -------------------------------------------------------------------------------------

const scatter = (n: number) => { const x = Math.sin(n * 12.9898 + 1.7) * 43758.5453; return x - Math.floor(x); };
/** A rock: slices of uneven size, laid on one another. */
function rock(name: string, x: number, y: number, z: number, wide: number, tall: number, color: string, seed: number): Part {
  const slice = (n: number, up: number, size: number) => v3((scatter(seed + n) - 0.5) * wide * 0.16, up * tall, (scatter(seed * 1.3 + n) - 0.5) * wide * 0.16, wide * size * (0.9 + 0.2 * scatter(seed * 2.1 + n)), wide * size * (0.76 + 0.24 * scatter(seed * 2.9 + n)));
  return { name, position: v3(x, y, z), rotation: [0, Math.round(scatter(seed * 3.7) * 360), 0], shape: "loft", level: true, path: [slice(0, -0.3, 1.1), slice(1, 0.12, 1), slice(2, 0.45, 0.78), slice(3, 0.75, 0.52), slice(4, 0.95, 0.26), slice(5, 1, 0.12)], color, roughness: 1, scenery: true };
}
const foam = (name: string, x: number, z: number, inner: number, outer: number, squash = 1): Part => ({ name, position: v3(x, 0.03, z), scale: [1, 1, squash], shape: "lathe", profile: [[r3(inner), 0], [r3((inner + outer) / 2), 0.05], [r3(outer), 0]], color: "#e6f6ff", roughness: 1, scenery: true });
const cloud = (name: string, x: number, y: number, z: number, size: number, seed: number): Part[] => Array.from({ length: 5 }, (_, n): Part => ({
  name: `${name} ${n + 1}`, position: v3(x + (n - 2) * size * 0.55, y + scatter(seed + n) * size * 0.18, z), shape: "sphere", radius: r3(size * (0.42 + 0.34 * scatter(seed * 1.9 + n) - Math.abs(n - 2) * 0.08)), scale: [1.25, 0.62, 0.7], color: "#f4f1fb", roughness: 1, scenery: true,
}));

/** The cove: a headland with the lighthouse and the keeper's house, a beach, a pier, and the rocks boats fear. */
function cove(): Part[] {
  const stone = "#7d7f92", dark = "#5f6178", wood = "#a9764c", woodDark = "#7d5236";
  const G = { scenery: true, roughness: 1 };
  const parts: Part[] = [
    { name: "Headland", position: [0, 0, 0], shape: "loft", level: true, path: [[0, -2, 0, 15.5, 13], [0, 0.4, 0, 14, 11.8], [0.4, 2, -0.3, 12.6, 10.6], [0.3, 3.6, -0.5, 11.4, 9.4], [0, 4.9, -0.4, 10.6, 8.8]], color: stone, ...G },
    { name: "Grass", position: [0, 0, 0], shape: "loft", level: true, path: [[0, 4.5, -0.4, 10.9, 9.1], [0, 5, -0.4, 10.9, 9], [0, 5.35, -0.4, 9.4, 7.7], [0, 5.5, -0.4, 5, 4]], color: "#6da06a", ...G },
    // Ledges round the cliff, and tussocks and flowers on top: large plain shapes look unfinished.
    ...[[0.9, 13.75, 11.6], [1.9, 12.95, 10.9], [2.7, 12.35, 10.35], [3.5, 11.75, 9.75]].map(([y, wide, tall], n): Part => ({ name: `Ledge ${n + 1}`, shape: "loft", level: true, rotation: [0, n % 2 ? 4 : -5, 0], path: [[0.2 + n * 0.05, y, -0.2, wide - 0.1, tall - 0.1], [0.2 + n * 0.05, y + 0.12, -0.2, wide, tall], [0.2 + n * 0.05, y + 0.3, -0.2, wide - 0.3, tall - 0.3]], color: n % 2 ? "#6c6f87" : "#8f91a3", ...G })),
    ...Array.from({ length: 16 }, (_, n): Part => { const a = 0.35 + n * 0.17, r = 0.9 + 0.06 * scatter(n); return { name: `Tussock ${n + 1}`, position: v3(Math.cos(a) * 10.4 * r, 5.2, Math.sin(a) * 8.7 * r - 0.4), shape: "cone", radius: r3(0.3 + 0.3 * scatter(n + 40)), height: r3(0.5 + 0.5 * scatter(n + 70)), color: n % 3 ? "#5c9160" : "#83b374", ...G }; }),
    ...Array.from({ length: 10 }, (_, n): Part => ({ name: `Boulder ${n + 1}`, ...rock("", -6.6 + n * 1.55 + scatter(n) * 0.7, 0.42, 9.6 + scatter(n + 9) * 0.9, 0.5 + 0.5 * scatter(n + 20), 0.5 + 0.8 * scatter(n + 30), n % 2 ? stone : "#6c6f87", n * 3 + 400), id: `boulder-${n + 1}` })).filter((_, n) => n !== 5 && n !== 6),
    ...Array.from({ length: 5 }, (_, n): Part => ({ name: `Shell ${n + 1}`, position: v3(-3.4 + scatter(n + 3) * 2.6, 0.44, 13.7 + scatter(n + 8) * 2.4), shape: "sphere", radius: 0.045, scale: [1.2, 0.5, 1], color: n % 2 ? "#f6d9cf" : "#f3ead8", ...G })),
    { name: "Beach", position: [0, 0, 0], shape: "loft", level: true, path: [[1, -1, 9, 15, 13], [1, -0.05, 9, 13.4, 11.4], [1, 0.4, 8.4, 10.8, 9], [1, 0.6, 7.6, 8, 6]], color: "#d9c79c", ...G },
    foam("Surf", 1, 8.9, 13.3, 14.2, 0.85), foam("Far surf", 0, 0, 14, 15, 0.84),
    // The lighthouse stands on the crown of the headland.
    { name: "Tower", id: "tower", position: [-2, 5.3, -1], shape: "lathe", profile: [[2.05, 0], [1.95, 0.5], [1.8, 1.4], [1.62, 4], [1.45, 7], [1.32, 10], [1.3, 10.6]], color: "#f6f1ea", ...G },
    ...[[1.4, 2.6], [6, 1.9]].map(([y, tall], n): Part => ({ name: `Red band ${n + 1}`, parent: "tower", position: [0, y, 0], shape: "lathe", profile: [[[1.84, 1.64][n], 0], [[1.75, 1.54][n], tall]], color: "#d9503f", ...G })),
    { name: "Gallery", parent: "tower", position: [0, 10.6, 0], shape: "cylinder", radius: 2, radius_top: 2.1, height: 0.3, color: "#59607c", ...G },
    { name: "Rail", parent: "tower", position: [0, 11.6, 0], shape: "torus", radius: 1.98, tube: 0.05, rotation: [90, 0, 0], color: "#59607c", ...G },
    ...Array.from({ length: 12 }, (_, n): Part => ({ name: `Rail post ${n + 1}`, parent: "tower", position: v3(Math.cos(n * Math.PI / 6) * 1.98, 11.15, Math.sin(n * Math.PI / 6) * 1.98), shape: "cylinder", radius: 0.035, height: 0.9, color: "#59607c", ...G })),
    { name: "Lamp room", parent: "tower", position: [0, 11.75, 0], shape: "cylinder", radius: 1.14, height: 2, color: "#ffe9a6", glow: true, ...G },
    ...Array.from({ length: 8 }, (_, n): Part => ({ name: `Lamp room bar ${n + 1}`, parent: "tower", position: v3(Math.cos(n * Math.PI / 4) * 1.17, 11.75, Math.sin(n * Math.PI / 4) * 1.17), shape: "cylinder", radius: 0.045, height: 2, color: "#454b66", ...G })),
    { name: "Roof", parent: "tower", position: [0, 12.72, 0], shape: "lathe", profile: [[1.5, 0], [1.42, 0.12], [0.9, 0.7], [0.3, 1.15], [0.1, 1.3], [0.02, 1.9]], color: "#d9503f", ...G },
    { name: "Door", parent: "tower", position: [0, 0.85, 1.86], shape: "loft", level: true, path: [[0, -0.8, 0.02, 0.42, 0.12], [0, 0.4, -0.05, 0.42, 0.12], [0, 0.75, -0.09, 0.2, 0.12]], color: "#6b4634", ...G },
    ...[3.4, 6.6, 9].map((y, n): Part => ({ name: `Window ${n + 1}`, parent: "tower", position: v3(0, y, 1.62 - y * 0.035), shape: "box", size: [0.34, 0.6, 0.12], color: "#ffd98a", glow: true, ...G })),
    // The light itself: two long beams that turn together, seen only while the lamp shines.
    { name: "Beams", id: "beam", parent: "tower", position: [0, 11.8, 0], shape: "sphere", radius: 0.62, color: "#fff6cf", glow: true, ...G },
    ...[0, 180].map((turn, n): Part => ({ name: `Beam ${n + 1}`, parent: "beam", rotation: [0, turn, 0], position: [0, 0, 0], shape: "loft", path: [[0, 0, 0.9, 0.7, 0.62], [0, 0, 24, 2.6, 2], [0, 0, 70, 7, 5]], color: "#ffe9a6", glow: true, opacity: 0.42, ...G })),
    ...[0, 180].map((turn, n): Part => ({ name: `Beam heart ${n + 1}`, parent: "beam", rotation: [0, turn, 0], position: [0, 0, 0], shape: "loft", path: [[0, 0, 0.9, 0.4, 0.36], [0, 0, 24, 1.3, 1], [0, 0, 70, 3.4, 2.4]], color: "#fff4cf", glow: true, opacity: 0.4, ...G })),
    // The keeper's house.
    { name: "House", id: "house", position: [4.2, 5.35, -0.6], rotation: [0, -18, 0], shape: "box", size: [3.2, 1.9, 2.4], offset: [0, 0.95, 0], color: "#efe3d2", ...G },
    { name: "House roof", parent: "house", position: [0, 1.85, 1.5], rotation: [0, 0, 0], shape: "extrude", outline: [[-1.95, 0], [1.95, 0], [0, 1.45]], offset: [0, 0, -3], depth: 3, color: "#4d6c95", ...G },
    ...[-0.85, 0.85].map((x, n): Part => ({ name: `House window ${n + 1}`, parent: "house", position: [x, 1.05, 1.22], shape: "box", size: [0.6, 0.6, 0.06], color: "#ffcf7a", glow: true, ...G })),
    { name: "House door", parent: "house", position: [0, 0.6, 1.22], shape: "box", size: [0.62, 1.2, 0.07], color: "#b0503c", ...G },
    { name: "Chimney", parent: "house", position: [1, 2.9, 0], shape: "box", size: [0.4, 1, 0.4], color: "#a8604e", ...G },
    // Steps down from the grass, and the pier.
    ...Array.from({ length: 7 }, (_, n): Part => ({ name: `Step ${n + 1}`, position: v3(1.5 + n * 0.12, 4.9 - n * 0.68, 8.3 + n * 0.62), shape: "box", size: [1.7, 0.7, 0.9], color: "#9b9aa8", ...G })),
    { name: "Pier", id: "pier", position: [5.5, 0.95, 18.5], shape: "box", size: [2.2, 0.16, 15], color: wood, ...G },
    ...Array.from({ length: 14 }, (_, n): Part => ({ name: `Plank ${n + 1}`, parent: "pier", position: v3(0, 0.085, -7 + n * 1.07), shape: "box", size: [2.24, 0.02, 0.06], color: woodDark, ...G })),
    ...Array.from({ length: 8 }, (_, n): Part => ({ name: `Pile ${n + 1}`, parent: "pier", position: v3(n % 2 ? 1.12 : -1.12, n > 5 ? 0.12 : -0.3, -2.6 + Math.floor(n / 2) * 3.2), shape: "cylinder", radius: 0.14, height: n > 5 ? 3 : 2.6, color: woodDark, ...G })),
    { name: "Pier lamp post", parent: "pier", position: [1.1, 1.3, 7.1], shape: "cylinder", radius: 0.05, height: 2.4, color: "#454b66", ...G },
    { name: "Pier lamp", parent: "pier", position: [1.1, 2.55, 7.1], shape: "sphere", radius: 0.16, color: "#ffd98a", glow: true, ...G },
    ...cloud("Cloud A", -150, 62, -210, 52, 3), ...cloud("Cloud B", 60, 78, -260, 64, 11), ...cloud("Cloud C", 190, 48, -150, 46, 23), ...cloud("Cloud D", -230, 40, 40, 50, 37), ...cloud("Cloud E", 210, 60, 160, 56, 41), ...cloud("Cloud F", -210, 84, 230, 50, 53), ...cloud("Cloud G", 40, 70, 260, 58, 61),
  ];
  const rocks: [number, number, number, number, number][] = [[-9.5, -0.3, 11, 1.7, 1.9], [-7.2, 0, 13.6, 1, 1.1], [-11.8, -0.3, 8, 2.2, 3], [11.6, -0.3, 8.6, 2, 2.6], [12.8, -0.4, 5, 2.4, 3.6], [-13.4, -0.5, 1, 2.4, 3], [13.6, -0.5, 0, 2.2, 3], [-3.2, 0.3, 12.5, 0.55, 0.6], [-4.4, 0.35, 11.4, 0.9, 0.8], [-1.6, 0.2, 14.4, 0.38, 0.4], [7.8, 0.4, 11, 0.7, 0.7]];
  rocks.forEach(([x, y, z, wide, tall], n) => parts.push(rock(`Rock ${n + 1}`, x, y, z, wide, tall, n % 2 ? stone : dark, n * 5 + 2)));
  // The Teeth: rocks out in the bay, with white water round them.
  const teeth: [number, number, number, number][] = [[-14, 44, 2.6, 4.6], [-9.4, 49, 1.7, 3], [-19, 52, 3, 5.4], [6, 52, 2.4, 4.4], [10.8, 47.6, 1.5, 2.6], [15, 55, 3, 5]];
  teeth.forEach(([x, z, wide, tall], n) => parts.push(rock(`Tooth ${n + 1}`, x, -0.6, z, wide, tall, dark, n * 7 + 90), foam(`Tooth surf ${n + 1}`, x, z, wide * 0.9, wide * 1.35)));
  return parts;
}

/** The lamp room at the top of the tower: glass all round, and the great lens in the middle. */
function lamproom(): Part[] {
  const iron = "#4b5474", brass = "#d9a441", wood = "#b98556";
  const G = { scenery: true, roughness: 1 };
  const around = Array.from({ length: 12 }, (_, n) => (n * Math.PI) / 6);
  return [
    { name: "Floor", position: [0, 0, 0], shape: "cylinder", radius: 2.75, height: 0.2, offset: [0, -0.1, 0], color: wood, ...G },
    ...Array.from({ length: 9 }, (_, n): Part => { const x = -2.2 + n * 0.55; return { name: `Board ${n + 1}`, position: v3(x, 0.004, 0), shape: "box", size: [0.022, 0.012, r3(2 * Math.sqrt(2.6 ** 2 - x * x))], color: "#8a5c3a", ...G }; }),
    { name: "Wall", position: [0, 0, 0], shape: "lathe", profile: [[2.86, 0], [2.86, 0.55], [2.62, 0.55], [2.62, 0]], color: "#5e7ba6", ...G },
    { name: "Sill", position: [0, 0.57, 0], shape: "lathe", profile: [[2.92, -0.03], [2.92, 0.035], [2.5, 0.035], [2.5, -0.03]], color: "#e9e2d6", ...G },
    ...around.map((a, n): Part => ({ name: `Post ${n + 1}`, position: v3(Math.cos(a + 0.26) * 2.74, 1.75, Math.sin(a + 0.26) * 2.74), shape: "cylinder", radius: 0.045, height: 2.4, color: iron, ...G })),
    { name: "Top ring", position: [0, 2.95, 0], shape: "lathe", profile: [[2.6, -0.1], [2.9, -0.1], [2.9, 0.2], [2.6, 0.2]], color: iron, ...G },
    { name: "Ceiling", position: [0, 3.05, 0], shape: "lathe", profile: [[2.9, 0], [1.4, 0.55], [0.1, 0.8]], color: "#39415f", ...G },
    // The lens on its stand: rings of glass round a lamp.
    { name: "Stand", id: "stand", position: [0, 0, 0], shape: "lathe", profile: [[0.55, 0], [0.55, 0.1], [0.3, 0.18], [0.24, 0.5], [0.34, 0.66], [0.52, 0.72], [0.52, 0.8], [0.05, 0.8]], color: "#6b7394", roughness: 0.3 },
    { name: "Lens", id: "lens", position: [0, 1.32, 0], shape: "lathe", profile: [[0.34, -0.5], [0.46, -0.34], [0.55, -0.12], [0.57, 0], [0.55, 0.12], [0.46, 0.34], [0.34, 0.5]], color: "#a8dcec", opacity: 0.3, roughness: 0.2 },
    ...[-0.46, -0.3, -0.15, 0.15, 0.3, 0.46].map((y, n): Part => ({ name: `Glass ring ${n + 1}`, parent: "lens", position: [0, y, 0], shape: "torus", radius: r3(0.585 * Math.sqrt(1 - (y * 1.45) ** 2)), tube: 0.018, rotation: [90, 0, 0], color: "#cfeef6", roughness: 0.2 })),
    ...[0, 60, 120, 180, 240, 300].map((a, n): Part => ({ name: `Brass rib ${n + 1}`, parent: "lens", rotation: [0, a, 0], shape: "loft", path: [[0.38, -0.5, 0, 0.016, 0.016], [0.52, -0.3, 0, 0.016, 0.016], [0.6, 0, 0, 0.016, 0.016], [0.52, 0.3, 0, 0.016, 0.016], [0.38, 0.5, 0, 0.016, 0.016]], color: brass, roughness: 0.2 })),
    { name: "Lens cap", parent: "lens", position: [0, 0.52, 0], shape: "lathe", profile: [[0.42, 0], [0.4, 0.06], [0.2, 0.2], [0.05, 0.24], [0.03, 0.34], [0.004, 0.36]], color: brass, roughness: 0.2 },
    { name: "Lens foot", parent: "lens", position: [0, -0.52, 0], shape: "cylinder", radius: 0.42, height: 0.06, color: brass, roughness: 0.2 },
    { name: "Lamp", id: "lamp", parent: "lens", position: [0, 0, 0], shape: "sphere", radius: 0.15, color: "#fff3c4", glow: true },
    { name: "Lamp light", parent: "lamp", shape: "sphere", radius: 1.15, color: "#ffdf8c", glow: true, opacity: 0.6, ...G },
    { name: "Beams", id: "beam", parent: "lens", position: [0, 0, 0], shape: "sphere", radius: 0.02, color: "#fff3c4", glow: true, ...G },
    ...[0, 180].flatMap((turn, n): Part[] => [[0.42, 0.34], [0.2, 0.3]].map(([wide, opacity], k): Part => ({ name: `Beam ${n * 2 + k + 1}`, parent: "beam", rotation: [0, turn, 0], shape: "loft", path: [[0, 0, 0.5, wide, wide], [0, 0, 8, r3(wide * 2.6), r3(wide * 2.4)], [0, 0, 40, wide * 9, wide * 8]], color: "#ffe9a6", glow: true, opacity, ...G }))),
    // The lever that lights it, a stool, a lantern and a blanket: someone lives here.
    { name: "Lever box", id: "box", position: [0, 0.3, 0.92], shape: "box", size: [0.3, 0.6, 0.24], color: "#6b7394", roughness: 0.3 },
    { name: "Lever", id: "lever", parent: "box", position: [0, 0.27, 0.05], rotation: [22, 0, 0], shape: "capsule", radius: 0.016, height: 0.34, offset: [0, 0.17, 0], color: "#d8dce8", roughness: 0.2 },
    { name: "Lever grip", parent: "lever", position: [0, 0.37, 0], rotation: [0, 0, 90], shape: "capsule", radius: 0.026, height: 0.16, color: "#d9503f", roughness: 0.3 },
    { name: "Stool", id: "stool", position: [1.75, 0.44, 0.9], shape: "cylinder", radius: 0.2, height: 0.05, color: "#8a5c3a" },
    ...[0, 120, 240].map((a, n): Part => ({ name: `Stool leg ${n + 1}`, parent: "stool", position: v3(Math.cos(a / 57.3) * 0.13, -0.22, Math.sin(a / 57.3) * 0.13), shape: "cylinder", radius: 0.02, height: 0.42, color: "#8a5c3a" })),
    { name: "Mug", parent: "stool", position: [0.04, 0.07, 0.02], shape: "lathe", profile: [[0.045, -0.05], [0.05, 0.05], [0.042, 0.05], [0.038, -0.03]], color: "#e8f1f4", roughness: 0.3 },
    { name: "Sea chest", id: "chest", position: [1.02, 0.12, -0.86], rotation: [0, 14, 0], shape: "box", size: [0.95, 0.24, 0.36], color: "#8a5c3a" },
    { name: "Chest lid", parent: "chest", position: [0, 0.14, 0], shape: "box", size: [1, 0.045, 0.4], color: "#a9764c" },
    { name: "Blanket", position: [-1.9, 0.12, 0.7], rotation: [0, 30, 0], shape: "loft", level: true, path: [[0, -0.12, 0, 0.42, 0.3], [0, 0, 0, 0.42, 0.3], [0, 0.08, 0, 0.32, 0.22]], color: "#c86a5a" },
    { name: "Pillow", position: [-2.05, 0.24, 0.55], rotation: [0, 40, 12], shape: "sphere", radius: 0.2, scale: [1, 0.4, 0.7], color: "#f1e6d0" },
  ];
}

/** Taku's boat: a small open boat with a mast, a lantern and a furled sail. Its bow is at +Z. */
function boat(): Part[] {
  const hull = "#e2e6ec", trim = "#d9503f", wood = "#a9764c";
  return [
    { name: "Hull", id: "hull", position: [0, 0, 0], shape: "loft", level: true, color: hull, roughness: 0.6, path: [[0, -0.35, 0, 0.42, 1.5], [0, -0.1, 0.02, 0.72, 1.85], [0, 0.2, 0.05, 0.92, 2.1], [0, 0.48, 0.1, 1.02, 2.28]] },
    { name: "Strake", parent: "hull", shape: "loft", level: true, color: trim, roughness: 0.6, path: [[0, 0.36, 0.08, 1.01, 2.24], [0, 0.5, 0.1, 1.06, 2.32], [0, 0.56, 0.1, 1.06, 2.32]] },
    { name: "Inside", parent: "hull", shape: "loft", level: true, color: "#8a5c3a", roughness: 0.9, path: [[0, 0.5, 0.1, 0.94, 2.18], [0, 0.6, 0.1, 0.94, 2.18]] },
    ...[-0.9, 0.5].map((z, n): Part => ({ name: `Bench ${n + 1}`, parent: "hull", position: [0, 0.72, z], shape: "box", size: [1.7, 0.07, 0.34], color: wood })),
    { name: "Mast", id: "mast", parent: "hull", position: [0, 0.6, 0.9], shape: "cylinder", radius: 0.055, radius_top: 0.035, height: 3, offset: [0, 1.5, 0], color: wood },
    { name: "Furled sail", parent: "mast", position: [0, 0.35, 0.09], shape: "loft", side: [1, 0, 0], path: [[0, 0, 0, 0.05, 0.05], [0, 0.5, 0.03, 0.13, 0.11], [0, 1.2, 0.02, 0.11, 0.1], [0, 1.9, 0, 0.04, 0.04]], color: "#f1e6d0" },
    { name: "Lantern", id: "lantern", parent: "mast", position: [0, 2.55, 0.14], shape: "sphere", radius: 0.1, color: "#ffc766", glow: true },
    { name: "Lantern light", parent: "lantern", shape: "sphere", radius: 0.55, color: "#ffc766", glow: true, opacity: 0.5, scenery: true },
    { name: "Tiller", parent: "hull", position: [0, 0.95, -1.75], rotation: [82, 0, 0], shape: "capsule", radius: 0.03, height: 0.7, color: wood },
    { name: "Rudder", parent: "hull", position: [0, 0.25, -2.25], shape: "box", size: [0.06, 1.1, 0.34], color: wood },
    { name: "Bow wave", parent: "hull", position: [0, 0.03, 0.3], shape: "lathe", scale: [1.02, 1, 2.2], profile: [[0.92, 0], [1.05, 0.08], [1.22, 0]], color: "#e6f6ff", scenery: true },
  ];
}

const NIGHT = { sky: ["#0d1440", "#33509a"], sun: [-5, 6, 5], sun_color: "#b9cdfd", shade: "#51579c", stars: 0.9, disc: false, shadows: true, water: { color: "#1d3f86", level: 0 }, haze: 0.06 };
const STORM = { sky: ["#0b1026", "#2b3657"], sun: [-4, 7, 4], sun_color: "#8fa3cf", shade: "#434a78", stars: 0, water: { color: "#17294f", level: 0 }, haze: 0.32 };
/** The storm from the lamp room, high above the same sea. */
const STORM_ABOVE = { ...STORM, water: { ...STORM.water, level: -16 } };
const DAWN = { sky: ["#6f9fe0", "#ffd3b0"], sun: [-6, 3.6, 7], sun_color: "#fff0d2", shade: "#a98cc0", stars: 0, water: { color: "#4f93c4", level: 0 }, haze: 0.05 };
const turning = (duration: number): Part => ({ id: "turn", name: "Turn the light", duration, loop: true, tracks: [{ part: "beam", rotation: [[0, 0, 0, 0], [r3(duration / 3), 0, 120, 0], [r3((duration * 2) / 3), 0, 240, 0], [duration, 0, 360, 0]] }] });
const rocking = (id: string, name: string, duration: number, pitch: number, roll: number, rise: number): Part => clip(id, name, duration, {
  hull: [[0, -pitch, 0, roll * 0.4], [r3(duration * 0.3), pitch * 0.6, 0, -roll], [r3(duration * 0.65), pitch, 0, roll], [duration, -pitch, 0, roll * 0.4]],
}, { hull: [[0, 0, rise, 0], [r3(duration * 0.3), 0, -rise * 0.4, 0], [r3(duration * 0.65), 0, -rise, 0], [duration, 0, rise, 0]] });

const portrait = { camera: { from: [0.72, 1, 2.2], to: [0, 0.68, 0] }, scene: { sky: ["#9ec7e8", "#eef4f2"], sun: [4, 6, 8], disc: false } };
const model = (parts: Part[], extra: Part) => ({ units: "m", style: "anime", ...extra, parts });
export const animeModels = {
  emi: () => model(person(EMI), { ...portrait, detail: "high", animations: personMoves(EMI.tall, ["stand", "walk", "run", "clasp", "hold", "lookout", "offer", "weep", "pull", "start", "cheer", "hug"]) }),
  taku: () => model(person(TAKU), { ...portrait, detail: "high", camera: { from: [0.72, 1.1, 2.4], to: [0, 0.76, 0] }, animations: personMoves(TAKU.tall, ["stand", "walk", "run", "steer", "shield", "welcome", "wave", "cheer", "hug"]) }),
  pico: () => model(pico(), { detail: "high", scene: { sky: ["#1b2450", "#48609f"], sun: [4, 6, 8], disc: false, stars: 0.4, sun_color: "#dfe6ff", shade: "#7a78b4" }, camera: { from: [0.2, 0.24, 0.82], to: [0, 0.15, 0] }, animations: picoMoves() }),
  cove: () => model(cove(), { detail: "high", scene: NIGHT, camera: { from: [16, 7, 40], to: [0, 8, 0] }, animations: [turning(9)] }),
  lamproom: () => model(lamproom(), { detail: "high", scene: { ...NIGHT, water: { color: "#1d3f86", level: -16 } }, camera: { from: [2.2, 1.7, 3.6], to: [0, 1.1, 0] }, animations: [turning(9)] }),
  boat: () => model(boat(), { detail: "high", scene: { ...NIGHT }, camera: { from: [4, 2.6, 5.4], to: [0, 1, 0] }, animations: [rocking("rock", "Rock gently", 3.6, 3, 4, 0.05), rocking("toss", "Tossed about", 1.9, 13, 15, 0.42)] }),
};

// ---- The film -----------------------------------------------------------------------------------

type Shot = Part & { id: string; seconds: number };
const WARM = { sun_color: "#ffe3b0", shade: "#6d649f" };
/** What the light turning in the tower does, on or off, for as long as a shot lasts. */
const lamp = (who: string, glow: number | number[][] = 1, from = 0): Part => ({ who, glow, acts: [{ play: "turn", from }] });
const PICO_LIES: Vec = [-2.45, 0.5, 15.5];

function shots(): Shot[] {
  return [
    { id: "open", title: "The cove at night", seconds: 6, set: "cove", cut: "black", cut_seconds: 1.2, actors: [lamp("cove", 1, 5.4)],
      camera: { from: [[0, 21, 5, 45], [6, 17, 6.5, 41]], to: [[0, -8, 46, 0], [2.6, -7, 44, 0], [5.4, 0, 9, 0]], zoom: 42 },
      say: [{ at: 0.7, seconds: 2.7, as: "title", text: "A Star for the Lighthouse" }], sounds: [{ at: 0, sound: "sea", volume: 0.8 }], note: "From the stars down to one small light." },
    { id: "keeper", title: "Emi keeps the light", seconds: 4, set: "lamproom", scene: WARM, actors: [lamp("lamproom", 1, 2.6), { who: "emi", at: [0.08, 0, 2.05], turn: 4, acts: [{ play: "stand", face: "gentle", look: [0.1, 0.1] }, { at: 3, face: "happy" }] }],
      camera: { from: [[0, 0.75, 1.25, 5], [4, 0.45, 1.2, 4.5]], to: [0.12, 1.02, 1.6], zoom: 30 }, say: [{ at: 0.6, seconds: 2.8, who: "emi", text: "Every boat gets a light to come home by." }], sounds: [{ at: 0, sound: "sea", volume: 0.4 }], note: "Who she is, in one line." },
    { id: "falling", title: "Something falls", seconds: 2.6, set: "cove", actors: [lamp("cove", 1, 6.4), { who: "pico", at: [[0, 70, 92, -110], [2.6, -52, 24, -80]], turn: -76, tilt: [30, 0, 0], size: 42, acts: [{ play: "fly", face: "afraid" }] }],
      camera: { from: [18, 1.6, 36], to: [[0, 9, 34, -40], [2.6, -9, 22, -40]], zoom: 52 }, effects: [{ kind: "speed", at: 0.1, seconds: 2.3, amount: 0.25, angle: 152 }], sounds: [{ at: 0.1, sound: "fall" }], note: "A star comes down like a dropped lamp." },
    { id: "seen", title: "Emi sees it", seconds: 1.8, set: "lamproom", scene: WARM, actors: [lamp("lamproom", 1, 4), { who: "emi", at: [0.08, 0, 2.05], turn: 4, acts: [{ play: "clasp", face: "surprised", look: [0.3, 0.7] }, { at: 0.7, face: "awe", look: [-0.2, 0.3] }] }],
      camera: { from: [[0, 0.35, 1.05, 3.5], [1.8, 0.3, 1.05, 3.3]], to: [0.09, 1.07, 2], zoom: 26 }, effects: [{ kind: "sparkles", amount: 0.5 }], sounds: [{ at: 0.2, sound: "chime" }, { at: 1.1, sound: "thud", volume: 0.5 }], note: "Hold on her eyes." },
    { id: "beach", title: "On the beach", seconds: 4, set: "cove", actors: [lamp("cove", 1, 7), { who: "pico", at: PICO_LIES, turn: 30, glow: [[0, 0.5], [0.5, 0.15], [1, 0.4], [1.6, 0]], acts: [{ play: "lie", face: "calm" }] },
        { who: "emi", at: [[0, -1.2, 0.5, 9.5], [1.5, -2.35, 0.43, 14.3]], turn: [[0, -14], [1.5, 0]], acts: [{ play: "run", face: "worried" }, { at: 1.5, play: "offer", face: "surprised", look: [0, -0.4] }, { at: 2.6, face: "awe", look: [0, -0.4] }] }],
      camera: { from: [[0, -3.7, 0.95, 18.2], [4, -3.3, 0.9, 17.4]], to: [[0, -1.9, 1.1, 13], [1.4, -2.35, 0.86, 14.6], [4, -2.42, 0.8, 14.9]], zoom: 30 }, say: [{ at: 2, seconds: 1.8, who: "emi", text: "Oh! You're a star." }], sounds: [{ at: 0, sound: "sea" }, ...[0.05, 0.31, 0.57, 0.83, 1.09, 1.35].map((at) => ({ at, sound: "step", volume: 0.6 }))], note: "She runs to him; he does not shine." },
    { id: "forgot", title: "I forgot how", seconds: 4, set: "cove", scene: { sun: [-6, 5, -2] }, actors: [lamp("cove", 1, 2), { who: "pico", at: PICO_LIES, turn: 196, glow: [[0, 0], [2.5, 0], [2.7, 0.25], [2.9, 0]], acts: [{ play: "droop", face: "sad", look: [0, 0.4] }, { at: 2.2, face: "sad", look: [0.2, -0.6] }] }, { who: "emi", at: [-2.35, 0.43, 14.3], acts: [{ play: "offer", face: "worried" }] }],
      camera: { from: [[0, -2.98, 0.92, 14.2], [4, -2.9, 0.86, 14.45]], to: [-2.45, 0.6, 15.5], zoom: 25 }, say: [{ at: 0.5, seconds: 3.1, who: "pico", text: "I was. I forgot how to shine." }], sounds: [{ at: 0, sound: "sea", volume: 0.8 }, { at: 2.5, sound: "fizzle", volume: 0.5 }], note: "Over her shoulder: he is very small." },
    { id: "stay", title: "Then stay", seconds: 3.6, set: "cove", scene: { sun: [5, 6, 6] }, actors: [lamp("cove", 1, 4), { who: "emi", at: [-2.35, 0.43, 14.3], acts: [{ play: "offer", face: "gentle", look: [0, -0.35] }, { at: 2.7, face: "happy", look: [0, -0.35] }] }],
      camera: { from: [[0, -3.35, 0.82, 15.85], [3.6, -3.25, 0.84, 15.7]], to: [-2.3, 1.2, 14.5], zoom: 30 }, say: [{ at: 0.4, seconds: 2.9, who: "emi", text: "Then stay with me until you remember." }], sounds: [{ at: 0, sound: "sea", volume: 0.8 }], note: "The offer the whole story turns on." },
    { id: "window", title: "The lantern out there", seconds: 4, set: "lamproom", scene: WARM, cut: "dissolve", actors: [lamp("lamproom", 1, 1.6), { who: "emi", at: [-0.05, 0, 2.05], turn: -8, acts: [{ play: "hold", face: "gentle", look: [0.2, -0.3] }, { at: 1, face: "happy", look: [-0.3, 0.2] }] }, { who: "pico", on: { who: "emi", part: "chest" }, at: [0, 0.0, 0.23], tilt: [-6, 0, 0], size: 0.92, glow: 0.12, acts: [{ play: "idle", face: "neutral", look: [0, 0.4] }, { at: 1.2, face: "awe", look: [-0.4, 0.2] }] }],
      camera: { from: [[0, -0.75, 1.1, 4.7], [4, -0.55, 1.1, 4.35]], to: [-0.03, 0.93, 2], zoom: 28 }, say: [{ at: 0.6, seconds: 3.1, who: "emi", text: "See that lantern? My brother Taku. He follows our light." }], sounds: [{ at: 0, sound: "sea", volume: 0.4 }], note: "What there is to lose." },
    { id: "taku", title: "Taku, nearly home", seconds: 3.2, set: "cove", scene: { sun: [3, 6, -5] }, actors: [lamp("cove", 1, 3.8), { who: "boat", at: [[0, 21, 0, 62], [3.2, 19.8, 0, 58.6]], turn: 200, acts: [{ play: "rock" }] }, { who: "taku", on: { who: "boat", part: "hull" }, at: [0.15, 0.6, -0.55], turn: -34, size: 1.2, acts: [{ play: "wave", face: "happy" }] }],
      camera: { from: [[0, 22.6, 1.75, 58.4], [3.2, 21.4, 1.75, 55.2]], to: [[0, 20.95, 1.72, 62.4], [3.2, 19.8, 1.72, 59.0]], zoom: 25 }, say: [{ at: 0.4, seconds: 2.5, who: "taku", text: "Nearly there! Put the kettle on, Emi!" }], sounds: [{ at: 0, sound: "sea" }], note: "Warm, and a little too sure." },
    { id: "storm", title: "The storm takes the light", seconds: 3, set: "cove", scene: STORM, actors: [lamp("cove", [[0, 1], [1.1, 1], [1.2, 0.2], [1.35, 1], [1.5, 0.1], [1.7, 0.7], [1.8, 0]], 5.8)], light: [[0, 1], [0.95, 1], [1, 3.2], [1.12, 1], [1.2, 2.8], [1.45, 0.9], [3, 0.8]],
      camera: { from: [[0, 14, 3, 40], [3, 12.5, 3.4, 37]], to: [0, 10.5, 0], zoom: 40, shake: 0.35 }, effects: [{ kind: "rain", amount: 0.9 }, { kind: "flash", at: 1, seconds: 0.18, color: "#dfe8ff" }], sounds: [{ at: 0, sound: "rain" }, { at: 1.02, sound: "thunder" }, { at: 1.5, sound: "fizzle" }], note: "One strike, and the lamp is out." },
    { id: "dark", title: "Dark", seconds: 2.6, set: "lamproom", scene: STORM_ABOVE, actors: [lamp("lamproom", 0), { who: "emi", at: [0.1, 0, 1.75], turn: 8, acts: [{ play: "stand", face: "surprised", look: [0, 0.4] }, { at: 0.35, play: "start", face: "afraid" }] }], light: [[0, 2], [0.2, 1]],
      camera: { from: [[0, 0.3, 1.1, 3.9], [2.6, 0.25, 1.1, 3.45]], to: [0.1, 0.98, 1.75], zoom: 28, shake: 0.12 }, effects: [{ kind: "rain", amount: 0.5 }, { kind: "focus", at: 0.35, seconds: 0.7, amount: 0.4, color: "#0a1030" }], say: [{ at: 0.7, seconds: 1.8, who: "emi", text: "No! Taku is still out there!" }], sounds: [{ at: 0, sound: "rain", volume: 0.5 }], note: "The turn begins on her face." },
    { id: "lost", title: "Among the Teeth", seconds: 3.6, set: "cove", scene: { ...STORM, sun: [4, 6, -4] }, actors: [lamp("cove", 0), { who: "boat", at: [[0, -11.6, 0, 40.4], [3.6, -10.8, 0, 38]], turn: 168, acts: [{ play: "toss" }] }, { who: "taku", on: { who: "boat", part: "hull" }, at: [-0.1, 0.6, -0.6], turn: -24, size: 1.2, acts: [{ play: "steer", face: "worried", look: [0.3, 0.2] }, { at: 1.6, face: "afraid", look: [-0.4, 0.2] }] }],
      light: [[0, 1], [2.4, 1], [2.5, 2.4], [2.7, 1]], camera: { from: [[0, -8.6, 1.5, 36.6], [3.6, -8, 1.6, 34.6]], to: [[0, -11.6, 1.75, 40.8], [3.6, -10.8, 1.75, 38.4]], zoom: 27, shake: 0.5, roll: [[0, -4], [1.8, 5], [3.6, -3]] },
      effects: [{ kind: "rain", amount: 1 }], say: [{ at: 0.6, seconds: 2.6, who: "taku", text: "The light... where is the light?" }], sounds: [{ at: 0, sound: "rain" }, { at: 0.2, sound: "wave" }, { at: 2.45, sound: "thunder", volume: 0.6 }], note: "Rocks behind him, and nothing to steer by." },
    { id: "lever", title: "The lever", seconds: 3, set: "lamproom", scene: STORM_ABOVE, actors: [lamp("lamproom", [[0, 0], [0.55, 0], [0.62, 0.3], [0.74, 0], [1.75, 0], [1.8, 0.22], [1.9, 0]]), { who: "emi", at: [0, 0, 1.5], turn: 180, acts: [{ play: "pull", face: "determined" }] }, { who: "pico", at: [1.72, 0.465, 0.9], turn: 256, glow: 0.05, acts: [{ play: "droop", face: "worried", look: [-0.4, 0.2] }] }],
      camera: { from: [[0, -1.85, 1.02, 0.35], [3, -1.65, 1, 0.5]], to: [0.3, 0.93, 1.3], zoom: 42 }, effects: [{ kind: "rain", amount: 0.4 }], say: [{ at: 0.3, seconds: 2.4, who: "emi", text: "Come on... please, come on!" }], sounds: [{ at: 0, sound: "rain", volume: 0.5 }, { at: 0.45, sound: "clank" }, { at: 1.65, sound: "clank" }, { at: 0.6, sound: "fizzle", volume: 0.4 }], note: "Pico watches from the stool." },
    { id: "weep", title: "It won't light", seconds: 3.6, set: "lamproom", scene: { ...STORM_ABOVE, sun: [5, 6, 6] }, actors: [lamp("lamproom", 0), { who: "emi", at: [1.2, 0, -0.7], turn: -4, acts: [{ play: "weep", face: "sad", look: [0, -0.4] }, { at: 1, face: "crying", look: [0, -0.3] }] }],
      camera: { from: [[0, 0.98, 0.42, 1.5], [3.6, 1.0, 0.46, 1.2]], to: [1.19, 0.68, -0.6], zoom: 30 }, say: [{ at: 0.9, seconds: 2.4, who: "emi", text: "It won't light. I can't bring him home." }], sounds: [{ at: 0, sound: "rain", volume: 0.4 }], note: "Slow. Let it be quiet." },
    { id: "small", title: "Only a small one", seconds: 3.4, set: "lamproom", scene: { ...STORM_ABOVE, sun: [5, 6, 6] }, actors: [lamp("lamproom", 0), { who: "emi", at: [0.95, 0, -0.6], turn: 34, acts: [{ play: "weep", face: "crying", look: [0.4, -0.3] }] }, { who: "pico", at: [[0, 1.8, 0, -0.1], [0.7, 1.5, 0, -0.02]], turn: -48, glow: [[0, 0.05], [2.4, 0.05], [2.7, 0.35], [3.4, 0.15]], acts: [{ play: "idle", face: "worried", look: [-0.4, 0.7] }, { at: 0.8, play: "droop", face: "sad", look: [-0.4, 0.5] }] }],
      camera: { from: [[0, 1.42, 0.5, 1.95], [3.4, 1.5, 0.46, 1.75]], to: [[0, 1.26, 0.5, -0.4], [3.4, 1.3, 0.46, -0.35]], zoom: 38 }, say: [{ at: 0.6, seconds: 2.5, who: "pico", text: "I'd help. But I'm only a small one." }], sounds: [{ at: 0, sound: "rain", volume: 0.4 }], note: "Both of them think they are not enough." },
    { id: "here", title: "Just be here", seconds: 4.6, set: "lamproom", scene: { ...STORM_ABOVE, sun: [4, 5, 7], sun_color: "#c3c2e8" }, actors: [lamp("lamproom", 0), { who: "emi", at: [0.95, 0, -0.6], turn: 26, acts: [{ play: "weep", face: "crying", look: [0.3, -0.4] }, { at: 1, play: "offer", face: "gentle", look: [0.2, -0.3] }, { at: 3.4, face: "happy", look: [0.2, -0.3] }] }],
      camera: { from: [[0, 1.45, 0.66, 1.05], [4.6, 1.38, 0.72, 0.85]], to: [1.02, 0.86, -0.5], zoom: 31 }, effects: [{ kind: "sparkles", at: 2.6, amount: 0.3 }], say: [{ at: 1, seconds: 1.7, who: "emi", text: "You don't have to be big." }, { at: 2.8, seconds: 1.6, who: "emi", text: "Just be here." }], sounds: [{ at: 0, sound: "rain", volume: 0.25 }, { at: 2.8, sound: "chime", volume: 0.6 }], note: "The line the film is about." },
    { id: "brave", title: "Then I'm here", seconds: 3, set: "lamproom", scene: { ...STORM_ABOVE, shade: "#4b4f86" }, actors: [lamp("lamproom", 0), { who: "pico", at: [1.52, 0, -0.12], turn: 4, glow: [[0, 0.1], [0.9, 0.2], [1.1, 0.7], [1.3, 0.4], [1.6, 1], [3, 1.12]], acts: [{ play: "droop", face: "surprised", look: [0, 0.3] }, { at: 1, play: "brave", face: "determined", look: [0, 0.2] }] }],
      camera: { from: [[0, 1.62, 0.2, 0.95], [3, 1.58, 0.16, 0.76]], to: [1.52, 0.19, -0.12], zoom: 29 }, effects: [{ kind: "sparkles", at: 1.1, amount: 0.9 }, { kind: "focus", at: 1.6, seconds: 1.4, amount: 0.5, color: "#fff0b8" }], say: [{ at: 1.4, seconds: 1.5, who: "pico", as: "bubble", text: "Then I'm here!" }], sounds: [{ at: 0.9, sound: "rise" }, { at: 1.6, sound: "chime" }], note: "He lights from the inside." },
    { id: "leap", title: "The leap", seconds: 2.6, set: "lamproom", scene: { ...STORM_ABOVE, shade: "#4b4f86" }, actors: [lamp("lamproom", [[0, 0], [2.04, 0], [2.1, 2]]), { who: "pico", at: [[0, 1.52, 0.02, -0.12], [0.35, 1.6, 0.5, 0.1], [1.1, 1.05, 1.62, 0.55], [1.7, 0.1, 1.28, 0.62]], turn: [[0, 270], [1.1, 280], [1.7, 200]], tilt: [-24, 0, 0], glow: 1.1, acts: [{ play: "fly", face: "determined" }] }],
      camera: { from: [[0, 0.7, 0.62, 2.25], [1.7, -0.3, 1.05, 2.3]], to: [[0, 1.35, 0.4, -0.1], [0.6, 1.3, 0.9, 0.1], [1.5, 0.05, 1.3, 0.3]], zoom: 48 }, effects: [{ kind: "speed", at: 0.3, seconds: 1.4, amount: 0.8, angle: 28 }, { kind: "impact", at: 1.75, seconds: 0.34 }, { kind: "flash", at: 2.09, seconds: 0.51 }], sounds: [{ at: 0.1, sound: "whoosh" }, { at: 1.75, sound: "burst" }], note: "Speed lines, one held impact, white." },
    { id: "blaze", title: "The light comes back", seconds: 4, set: "cove", scene: { ...STORM, haze: 0.2 }, cut: "white", cut_seconds: 0.7, actors: [lamp("cove", [[0, 2], [4, 1.6]], 6)], light: [[0, 1.6], [4, 1.2]],
      camera: { from: [[0, 6, 14, 19], [4, 19, 8, 46]], to: [[0, -2, 16.6, -1], [4, 0, 11, 0]], zoom: 42 }, effects: [{ kind: "rain", seconds: 2.2, amount: 0.35 }, { kind: "sparkles", at: 0.8, amount: 0.6 }], sounds: [{ at: 0, sound: "beam" }, { at: 0, sound: "rain", volume: 0.3 }], note: "The biggest picture in the film." },
    { id: "there", title: "There it is", seconds: 2.8, set: "cove", scene: { ...STORM, sun: [1.5, 4, -6], sun_color: "#ffe9b4", shade: "#565b93" }, actors: [lamp("cove", 1.3, 2.4), { who: "boat", at: [[0, -10.8, 0, 38], [2.8, -9.4, 0, 34]], turn: 164, acts: [{ play: "rock" }] }, { who: "taku", on: { who: "boat", part: "hull" }, at: [-0.1, 0.6, -0.6], turn: -18, size: 1.2, acts: [{ play: "stand", face: "surprised", look: [0, 0.3] }, { at: 0.7, play: "cheer", face: "joy" }] }], light: [[0, 0.7], [0.4, 1.5], [2.8, 1.3]],
      camera: { from: [[0, -7.9, 1.7, 34.4], [2.8, -6.6, 1.7, 30.6]], to: [[0, -10.8, 1.78, 38.4], [2.8, -9.4, 1.78, 34.4]], zoom: 27 }, effects: [{ kind: "sparkles", amount: 0.4 }], say: [{ at: 0.7, seconds: 1.9, who: "taku", text: "There it is! Hold on, I'm coming!" }], sounds: [{ at: 0, sound: "sea" }], note: "The light on his face says it all." },
    { id: "pier", title: "Morning on the pier", seconds: 4.4, set: "cove", scene: DAWN, cut: "dissolve", cut_seconds: 0.8, actors: [lamp("cove", 0.5), { who: "boat", at: [8.6, 0, 22.4], turn: 6, acts: [{ play: "rock" }] }, { who: "taku", at: [5.5, 1.04, 22.4], turn: 180, size: 1.2, acts: [{ play: "welcome", face: "joy" }, { at: 1.9, play: "hug", face: "joy" }] }, { who: "emi", at: [[0, 5.5, 1.04, 14.6], [1.9, 5.46, 1.04, 22]], turn: 0, acts: [{ play: "run", face: "joy" }, { at: 1.85, play: "hug", face: "joy" }] }],
      camera: { from: [[0, 1.6, 2.2, 26.6], [2, 2.7, 2.0, 25.2], [4.4, 3.0, 1.95, 24.8]], to: [[0, 5.2, 1.9, 19.6], [2, 5.4, 1.85, 22], [4.4, 5.45, 1.88, 22.2]], zoom: 32 }, effects: [{ kind: "petals", amount: 0.3, color: "#ffffff" }], say: [{ at: 2.2, seconds: 2, who: "taku", text: "You kept the light on!" }], sounds: [{ at: 0, sound: "sea", volume: 0.8 }, { at: 0.2, sound: "gull" }, ...[0.1, 0.36, 0.62, 0.88, 1.14, 1.4, 1.66].map((at) => ({ at, sound: "step", volume: 0.8 }))], note: "Run, run, run, stop." },
    { id: "we", title: "We did", seconds: 3.2, set: "cove", scene: DAWN, actors: [lamp("cove", 0.5), { who: "taku", at: [5.98, 1.04, 21.9], turn: -8, size: 1.2, acts: [{ play: "stand", face: "happy", look: [-0.5, -0.2] }, { at: 1.6, face: "surprised", look: [-0.7, -0.2] }] }, { who: "emi", at: [5.4, 1.04, 22], turn: 6, acts: [{ play: "stand", face: "happy", look: [0.4, 0.3] }, { at: 1.3, face: "gentle", look: [0.7, 0.1] }] }, { who: "pico", on: { who: "emi", part: "chest" }, at: [0.135, 0.245, 0.01], turn: -4, size: 0.72, glow: 0.9, acts: [{ play: "idle", face: "happy" }] }],
      camera: { from: [[0, 5.5, 2.16, 25.6], [3.2, 5.55, 2.16, 25.1]], to: [5.68, 2.13, 22], zoom: 29 }, say: [{ at: 0.8, seconds: 1.8, who: "emi", text: "We did." }], sounds: [{ at: 0, sound: "sea", volume: 0.7 }], note: "She gives the credit away." },
    { id: "home", title: "I remember now", seconds: 3.8, set: "cove", scene: DAWN, actors: [lamp("cove", 0.5), { who: "emi", at: [5.4, 1.04, 22], turn: 10, acts: [{ play: "stand", face: "gentle", look: [0.6, 0.1] }, { at: 2.4, face: "calm" }] }, { who: "pico", on: { who: "emi", part: "chest" }, at: [0.135, 0.245, 0.01], turn: -4, size: 0.72, glow: [[0, 0.9], [3.8, 1.15]], acts: [{ play: "idle", face: "awe", look: [-0.3, 0.3] }, { at: 2.2, play: "dance", face: "joy" }] }],
      camera: { from: [[0, 5.95, 2.15, 24], [3.8, 5.9, 2.15, 23.7]], to: [5.5, 2.09, 22], zoom: 24 }, effects: [{ kind: "sparkles", amount: 0.6 }], say: [{ at: 0.4, seconds: 3, who: "pico", text: "I remember now. You shine for someone." }], sounds: [{ at: 0, sound: "sea", volume: 0.6 }, { at: 2.2, sound: "chime" }], note: "He has the last line." },
    { id: "end", title: "One small light", seconds: 5, set: "cove", scene: { sky: ["#1a1f5c", "#f0956f"], sun: [-6, 3, 4], sun_color: "#ffc9a0", shade: "#6b5aa0", stars: 0.6, water: { color: "#4a4f96", level: 0 } }, cut: "dissolve", cut_seconds: 1, actors: [lamp("cove", 1.2, 5.6)],
      camera: { from: [[0, 17, 6.5, 41], [5, 21, 5, 47]], to: [[0, -20, 11, 0], [1.6, -36, 12, 0], [5, -40, 14, 0]], zoom: 47 }, say: [{ at: 1.4, seconds: 3.2, as: "title", text: "The End" }], effects: [{ kind: "sparkles", amount: 0.4 }, { kind: "fade", at: 4, seconds: 1 }], sounds: [{ at: 0, sound: "sea" }], note: "Back to the first picture, with one more star in it." },
  ];
}

const layer = (wave: string, from: number, to: number, length: number, volume: number, more: Part = {}): Part => ({ wave, from, to, length, volume, ...more });
const through = (type: string, from: number, to = from): Part => ({ filter: { type, from, to } });
/** Every sound in the film, as waves and noise with numbers: nothing is recorded or loaded. */
const filmEffects = (): Part[] => [
  { id: "sea", name: "The sea at night", layers: [layer("noise", 400, 400, 5.8, 0.2, { attack: 1.8, release: 2.6, ...through("lowpass", 420, 700) }), layer("noise", 900, 900, 3.4, 0.07, { start: 1.6, attack: 1.4, release: 1.8, ...through("bandpass", 1800, 900) })] },
  { id: "rain", name: "Rain and wind", layers: [layer("noise", 3000, 3000, 4.6, 0.13, { attack: 0.25, release: 1.2, ...through("highpass", 2400) }), layer("noise", 300, 300, 4.8, 0.3, { attack: 0.5, release: 1.6, ...through("bandpass", 240, 420) })] },
  { id: "thunder", name: "Thunder", layers: [layer("noise", 900, 900, 0.5, 0.75, { attack: 0.002, release: 0.4, ...through("lowpass", 3200, 500) }), layer("noise", 200, 200, 3.8, 0.8, { start: 0.08, attack: 0.05, release: 3.2, ...through("lowpass", 260, 70) }), layer("sine", 62, 34, 2.4, 0.5, { attack: 0.02, release: 2 })] },
  { id: "wave", name: "A wave breaks on the hull", layers: [layer("noise", 500, 500, 2.2, 0.5, { attack: 0.25, release: 1.7, ...through("lowpass", 1500, 260) })] },
  { id: "fall", name: "A star falls", layers: [layer("sine", 2300, 420, 2.3, 0.2, { attack: 0.3, release: 0.7, vibrato: { rate: 11, depth: 26 } }), layer("triangle", 3450, 640, 2.2, 0.06, { attack: 0.3, release: 0.7 }), layer("noise", 2000, 2000, 2.3, 0.09, { attack: 0.5, release: 0.9, ...through("bandpass", 5200, 900) })] },
  { id: "thud", name: "It lands, far off", layers: [layer("sine", 92, 40, 0.6, 0.8, { release: 0.5 }), layer("noise", 200, 200, 0.7, 0.25, { release: 0.6, ...through("lowpass", 500, 120) })] },
  { id: "step", name: "A boot on the ground", layers: [layer("noise", 400, 400, 0.09, 0.4, { attack: 0.003, release: 0.07, ...through("lowpass", 1100, 300) }), layer("sine", 130, 70, 0.08, 0.3, { release: 0.06 })] },
  { id: "chime", name: "A small bright bell", layers: [layer("sine", 1318.5, 1318.5, 1.5, 0.16, { attack: 0.004, release: 1.4 }), layer("sine", 1975.5, 1975.5, 1.7, 0.12, { start: 0.09, attack: 0.004, release: 1.6 }), layer("sine", 2637, 2637, 1.9, 0.07, { start: 0.18, attack: 0.004, release: 1.8 })] },
  { id: "fizzle", name: "A light goes out", layers: [layer("square", 120, 60, 0.22, 0.16, { release: 0.1, vibrato: { rate: 42, depth: 60 } }), layer("noise", 3000, 3000, 0.4, 0.22, { attack: 0.004, release: 0.36, ...through("bandpass", 4200, 800) })] },
  { id: "clank", name: "The lever", layers: [layer("square", 420, 300, 0.12, 0.13, { attack: 0.002, release: 0.1, ...through("lowpass", 2600, 900) }), layer("triangle", 910, 860, 0.3, 0.14, { attack: 0.002, release: 0.28 }), layer("noise", 1000, 1000, 0.06, 0.3, { attack: 0.002, release: 0.05, ...through("bandpass", 1900) })] },
  { id: "rise", name: "Light gathers", layers: [layer("sine", 330, 1320, 1.3, 0.16, { attack: 0.7, release: 0.4 }), layer("triangle", 495, 1980, 1.3, 0.06, { attack: 0.8, release: 0.4 }), layer("noise", 2000, 2000, 1.4, 0.07, { attack: 1, release: 0.3, ...through("bandpass", 900, 6000) })] },
  { id: "whoosh", name: "He leaps", layers: [layer("noise", 800, 800, 1.6, 0.42, { attack: 1.0, release: 0.4, ...through("bandpass", 380, 3800) }), layer("sine", 260, 1040, 1.6, 0.14, { attack: 0.9, release: 0.3 })] },
  { id: "burst", name: "The lamp takes him in", layers: [layer("sine", 118, 34, 1.4, 0.9, { attack: 0.002, release: 1.2 }), layer("noise", 1000, 1000, 1.1, 0.55, { attack: 0.002, release: 1, ...through("lowpass", 7000, 300) }), layer("sine", 1174.7, 1174.7, 2.4, 0.16, { attack: 0.004, release: 2.3 }), layer("sine", 1760, 1760, 2.6, 0.1, { start: 0.05, attack: 0.004, release: 2.5 })] },
  { id: "beam", name: "The great light hums", layers: [layer("sine", 146.8, 146.8, 3.8, 0.16, { attack: 0.3, release: 2 }), layer("sine", 220, 220, 3.8, 0.1, { attack: 0.4, release: 2 }), layer("noise", 1000, 1000, 3, 0.08, { attack: 0.05, release: 2.6, ...through("bandpass", 2400, 500) })] },
  { id: "gull", name: "Gulls", layers: [layer("triangle", 1250, 820, 0.34, 0.09, { attack: 0.04, release: 0.16, vibrato: { rate: 14, depth: 40 } }), layer("triangle", 1300, 840, 0.32, 0.08, { start: 0.46, attack: 0.04, release: 0.16, vibrato: { rate: 14, depth: 40 } }), layer("triangle", 1180, 760, 0.42, 0.05, { start: 1.1, attack: 0.05, release: 0.2, vibrato: { rate: 12, depth: 36 } })] },
];

type Note = [number, string, number];
/**
 * One piece as long as the film. At 120 beats a minute a beat is half a second, so each part is
 * written at the second its shot begins: the theme, its shadow in the storm, and its return.
 */
function score(): Part {
  const box: Note[] = [], voice: Note[] = [], pad: Note[] = [], bass: Note[] = [], kick: number[] = [], hat: number[] = [];
  const beat = (second: number) => r3(second * 2);
  const tune = (into: Note[], start: number, text: string, step = 0.5) => {
    // "F#5:2" is a note held for two steps, "-" a rest of one.
    let at = start;
    for (const word of text.split(" ")) { const [name, held] = word.split(":"), long = Number(held ?? 1) * step; if (name !== "-") into.push([beat(at), name, r3(long * 2 + (into === box ? 1.4 : 0))]); at += long; }
  };
  const chords: Record<string, [string, string[]]> = { D: ["D2", ["F#3", "A3", "D4"]], A: ["A2", ["E3", "A3", "C#4"]], Bm: ["B1", ["F#3", "B3", "D4"]], G: ["G2", ["G3", "B3", "D4"]], Em: ["E2", ["G3", "B3", "E4"]], Dm: ["D2", ["F3", "A3", "D4"]], Bb: ["Bb1", ["F3", "Bb3", "D4"]], Gm: ["G1", ["G3", "Bb3", "D4"]], Asus: ["A1", ["E3", "A3", "D4"]] };
  const under = (start: number, names: string, each: number, low = true) => names.split(" ").forEach((name, n) => {
    const [root, high] = chords[name];
    for (const note of high) pad.push([beat(start + n * each), note, r3(each * 2)]);
    if (low) bass.push([beat(start + n * each), root, r3(each * 2 - 0.1)]);
  });
  // Night: the theme on a music box, over soft chords.
  under(0.4, "D G D A", 3); tune(box, 0.8, "A5 D6 F#6:2 E6 D6 A5:3 - B5 D6 A5:3 - F#5 A5 E5:4");
  under(12.6, "Bm G D A Bm G A", 2.9); tune(box, 13, "F#6:2 E6:2 D6:3 - A5 B5 D6 E6 F#6:3 - - D6 B5 A5:4 - F#5 A5 B5:3 - A5 F#5 E5:4 - - D5 E5 F#5:3 - A5 F#5 E5:3");
  // The storm: low, in the minor, with a pulse.
  under(33.2, "Dm Bb Gm Asus", 3.05, false);
  for (let n = 0; n < 48; n += 1) bass.push([beat(33.2 + n * 0.25), ["D2", "Bb1", "G1", "A1"][Math.floor(n / 12)], 0.4]);
  for (let n = 0; n < 16; n += 1) kick.push(beat(33.2 + n * 0.75));
  tune(voice, 34.4, "D4:3 F4 E4:4 Bb3:3 D4 C#4:4 G4:3 F4 E4:3 C#4:4");
  // On the floor of the lamp room: almost nothing, then the theme, asked as a question.
  under(45.6, "Bb Gm Dm", 2.3, false); tune(box, 46.2, "A5:2 F5:3 - E5 F5 D5:4 - A5:2 F5 E5 D5:3");
  under(52.6, "G A", 2.3); tune(box, 53.2, "B5 D6 A5:3 - B5 C#6 E6:2");
  // He lights, he leaps, and there is one beat of nothing before the light.
  under(57.2, "Bm A", 1.9); tune(box, 58, "D5 F#5 A5 B5 D6 F#6 A6:3", 0.25);
  for (let n = 0; n < 12; n += 1) box.push([beat(60 + n * 0.14), ["D5", "F#5", "A5", "D6", "F#6", "A6"][n % 6], 0.8]);
  for (let n = 0; n < 14; n += 1) hat.push(beat(60 + n * 0.125));
  // The theme in full.
  under(62.7, "D A Bm G", 1.7); tune(voice, 62.7, "F#4:2 A4:2 D5:3 C#5 B4:2 A4 F#4 G4:2 B4:2", 0.425); tune(box, 62.7, "D6 A5 F#6 A5 E6 A5 C#6 A5 D6 B5 F#6 B5 D6 B5 G6 B5", 0.425);
  for (let n = 0; n < 8; n += 1) { kick.push(beat(62.7 + n * 0.85)); hat.push(beat(62.7 + n * 0.85 + 0.425)); }
  // Morning: the same theme, slower, and home.
  under(69.5, "D G D A Bm G", 2.1); tune(box, 69.9, "A5 D6 F#6:2 E6 D6 A5:3 - B5 D6 A5:3 - F#5 A5 B5 D6 E6:3 - F#6 E6 D6:3"); tune(voice, 73.8, "F#4:3 E4 D4:4 B3:3 D4 A3:4");
  under(82.2, "D", 3.4); tune(box, 82.3, "A5 D6 F#6 A6:4", 0.32);
  const order = (notes: Note[]) => notes.sort((a, b) => a[0] - b[0]);
  return { name: "One small light", tempo: 120, beats: 172, volume: 0.25, echo: 0.42, tracks: [
    { wave: "triangle", volume: 0.42, pluck: true, notes: order(box) }, { wave: "sine", volume: 0.34, attack: 0.09, release: 0.3, notes: order(voice) }, { wave: "triangle", volume: 0.115, attack: 0.5, release: 0.9, notes: order(pad) },
    { wave: "sine", volume: 0.4, attack: 0.03, release: 0.25, notes: order(bass) }, { wave: "kick", volume: 0.5, notes: kick }, { wave: "hat", volume: 0.16, notes: hat.sort((a, b) => a - b) },
  ] };
}

export const FILM_CAST = [
  { id: "emi", widget: "anime-emi", name: "Emi", color: "#ffc95a", voice: 300 },
  { id: "taku", widget: "anime-taku", name: "Taku", color: "#7cc8ee", voice: 180 },
  { id: "pico", widget: "anime-pico", name: "Pico", color: "#ffe58a", voice: 740 },
  { id: "cove", widget: "anime-cove", name: "The cove" },
  { id: "lamproom", widget: "anime-lamproom", name: "The lamp room" },
  { id: "boat", widget: "anime-boat", name: "Taku's boat" },
];

/** The finished film. */
export const animeFilm = () => ({ style: "anime", glow: 0.35, cast: FILM_CAST, shots: shots(), sounds: filmEffects(), music: score() });
export { DAWN, NIGHT, STORM };
