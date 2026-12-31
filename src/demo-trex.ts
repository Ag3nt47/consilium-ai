// The T. rex of the browser demo's scene=trex: a game character taken from a blockout to a rigged,
// animated, textured model with sound, in the steps a council would post it. Everything here is
// the plain data of a `model` widget (docs/GENERATIVE_WIDGETS.md): shapes, joints, keys, sounds.
// Metres, Y up, facing +X. Each part's point is its joint, so a rotation about Z swings it in
// the plane it walks in: positive lifts what points forward, and swings a leg forward.

type Part = Record<string, unknown>;
type Key = [number, number, number, number];
const r2 = (value: number) => Math.round(value * 100) / 100;

const HIP = 3.62;
const CLAY = "#9aa3a8";

/** The first pass: a dozen boxes that only settle the size and the stance. */
export function trexBlockout() {
  const box = (name: string, size: number[], position: number[], rotation = [0, 0, 0]): Part => ({ name, shape: "box", size, position, rotation, color: "#7f8a91" });
  return {
    units: "m", detail: "low", shading: "flat", ground: true, note: "Blockout: 12.3 m nose to tail, hips 3.6 m off the ground.",
    parts: [
      box("Hips", [1.6, 1.7, 1.5], [0, HIP, 0]),
      box("Chest", [2.6, 1.9, 1.6], [2, HIP + 0.15, 0], [0, 0, 4]),
      box("Neck", [1.5, 1.1, 0.9], [3.9, HIP + 0.9, 0], [0, 0, 32]),
      box("Head", [2.1, 1.1, 1], [5.4, HIP + 1.55, 0], [0, 0, -4]),
      box("Jaw", [1.6, 0.3, 0.8], [5.5, HIP + 0.85, 0], [0, 0, -8]),
      box("Tail base", [2.4, 1.2, 1.1], [-1.9, HIP + 0.05, 0]),
      box("Tail middle", [2.4, 0.75, 0.7], [-4.2, HIP + 0.1, 0]),
      box("Tail tip", [2.4, 0.35, 0.35], [-6.5, HIP + 0.12, 0]),
      ...[0.75, -0.75].flatMap((z, side) => [
        box(`Thigh ${side ? "R" : "L"}`, [0.8, 1.7, 0.7], [0.45, HIP - 0.85, z], [0, 0, 20]),
        box(`Shin ${side ? "R" : "L"}`, [0.5, 1.5, 0.5], [0.45, HIP - 2.2, z], [0, 0, -24]),
        box(`Foot ${side ? "R" : "L"}`, [1.3, 0.3, 0.7], [0.75, 0.15, z]),
      ]),
      box("Arm L", [0.25, 0.6, 0.2], [3, HIP - 0.75, 0.75], [0, 0, 30]),
      box("Arm R", [0.25, 0.6, 0.2], [3, HIP - 0.75, -0.75], [0, 0, 30]),
    ],
  };
}

interface Look { skin: string; back: string; belly: string; claw: string; pattern: string }
const CLAY_LOOK: Look = { skin: CLAY, back: CLAY, belly: CLAY, claw: CLAY, pattern: "none" };
const SKIN_LOOK: Look = { skin: "#7a7448", back: "#33371f", belly: "#cdbf93", claw: "#2a2622", pattern: "hide" };

/** The anatomy: smooth lofts hung from one another, hips first. */
function trexParts(look: Look): Part[] {
  const painted = look.pattern !== "none";
  const hide = (color: string, scale = 3): Part => (painted ? { color, color2: look.back, pattern: look.pattern, pattern_scale: scale + 2, roughness: 0.78 } : { color, roughness: 0.9 });
  // Limbs are mottled all round: a leg has no back and belly of its own.
  const limb = (scale = 4): Part => (painted ? { color: "#757048", color2: look.back, pattern: "scales", pattern_scale: scale + 1, roughness: 0.78 } : { color: look.skin, roughness: 0.9 });
  const parts: Part[] = [
    { id: "hips", name: "Hips", shape: "loft", position: [0, HIP, 0], path: [[-0.9, 0.02, 0, 0.74, 0.86], [0, 0, 0, 0.9, 1.04], [0.9, 0.02, 0, 0.88, 1.02]], ...hide(look.skin) },
    { id: "chest", name: "Chest", parent: "hips", shape: "loft", position: [0.7, 0.02, 0], path: [[0, 0, 0, 0.9, 1.06], [1.2, 0.04, 0, 1.04, 1.3], [2.2, 0.2, 0, 0.9, 1.14], [2.9, 0.44, 0, 0.6, 0.78]], ...hide(look.skin) },
    { id: "belly", name: "Belly", parent: "chest", shape: "loft", position: [0, -0.34, 0], path: [[-0.5, 0, 0, 0.72, 0.74], [1.1, -0.12, 0, 0.84, 0.96], [2.3, 0.1, 0, 0.64, 0.74]], color: look.belly, roughness: 0.9 },
    { id: "neck", name: "Neck", parent: "chest", shape: "loft", position: [2.7, 0.36, 0], path: [[0, 0, 0, 0.6, 0.78], [0.7, 0.44, 0, 0.52, 0.68], [1.35, 0.95, 0, 0.48, 0.6]], ...hide(look.skin, 3) },
    { id: "head", name: "Skull", parent: "neck", shape: "loft", position: [1.3, 0.98, 0], path: [[-0.35, 0, 0, 0.5, 0.56], [0.35, 0.12, 0, 0.64, 0.62], [1.05, 0.06, 0, 0.52, 0.48], [1.8, -0.04, 0, 0.42, 0.36], [2.25, -0.1, 0, 0.34, 0.28]], ...hide(look.skin, 3) },
    { id: "jaw", name: "Jaw", parent: "head", shape: "loft", position: [0.12, -0.36, 0], path: [[0, 0.04, 0, 0.46, 0.24], [0.85, -0.07, 0, 0.42, 0.22], [1.6, -0.04, 0, 0.34, 0.16], [2.02, 0.02, 0, 0.25, 0.11]], ...hide(look.belly === CLAY ? CLAY : "#8a8a58", 3) },
    { id: "tongue", name: "Tongue", parent: "jaw", shape: "loft", position: [0.3, 0.12, 0], path: [[0, 0, 0, 0.2, 0.06], [0.8, 0.02, 0, 0.18, 0.06], [1.3, 0.03, 0, 0.1, 0.04]], color: painted ? "#b4575f" : CLAY, roughness: 0.4 },
  ];
  for (const [side, z] of [["L", 1], ["R", -1]] as const) {
    parts.push(
      { name: `Brow ${side}`, parent: "head", shape: "loft", position: [0.3, 0.54, 0.34 * z], path: [[0, 0, 0, 0.15, 0.11], [0.4, 0.08, 0.03 * z, 0.19, 0.13], [0.85, -0.03, 0, 0.11, 0.08]], ...hide(look.back === CLAY ? CLAY : look.back, 3) },
      { name: `Eye ${side}`, parent: "head", shape: "sphere", radius: 0.11, position: [0.64, 0.38, 0.49 * z], color: painted ? "#e8b730" : "#c7ced2", roughness: 0.15 },
      { name: `Pupil ${side}`, parent: "head", shape: "sphere", radius: 0.055, scale: [0.6, 1.25, 0.6], position: [0.68, 0.38, 0.57 * z], color: "#0b0b0c", roughness: 0.1 },
      { name: `Nostril ${side}`, parent: "head", shape: "sphere", radius: 0.05, position: [2.36, 0.08, 0.16 * z], color: "#1c1a17" },
    );
    // Teeth: cones under the skull and on the jaw, longest in the middle of each row.
    for (let i = 0; i < 7; i += 1) {
      const along = 0.62 + i * 0.26;
      const reach = 0.45 - i * 0.028;
      parts.push({ name: `Upper tooth ${side}${i + 1}`, parent: "head", shape: "cone", radius: 0.05, height: r2(0.2 + 0.1 * Math.sin((i / 6) * Math.PI)), position: [r2(along), r2(-0.34 - i * 0.014), r2(reach * z)], rotation: [180, 0, 0], color: painted ? "#f1ead6" : "#d9dee1", roughness: 0.3 });
      if (i < 6) parts.push({ name: `Lower tooth ${side}${i + 1}`, parent: "jaw", shape: "cone", radius: 0.042, height: r2(0.14 + 0.07 * Math.sin((i / 5) * Math.PI)), position: [r2(0.55 + i * 0.26), 0.22, r2((0.38 - i * 0.032) * z)], color: painted ? "#f1ead6" : "#d9dee1", roughness: 0.3 });
    }
    // A leg: thigh, shin, ankle and a three-toed foot.
    parts.push(
      { id: `thigh${side}`, name: `Thigh ${side}`, parent: "hips", shape: "loft", position: [0.2, -0.12, 0.78 * z], path: [[-0.1, 0.3, 0, 0.46, 0.92], [0.28, -0.7, 0, 0.46, 0.78], [0.58, -1.5, 0, 0.32, 0.46]], ...limb() },
      { id: `shin${side}`, name: `Shin ${side}`, parent: `thigh${side}`, shape: "loft", position: [0.58, -1.5, 0], path: [[0, 0.06, 0, 0.32, 0.48], [-0.26, -0.6, 0, 0.28, 0.4], [-0.55, -1.25, 0, 0.19, 0.23]], ...limb() },
      { id: `ankle${side}`, name: `Ankle ${side}`, parent: `shin${side}`, shape: "loft", position: [-0.55, -1.25, 0], path: [[0, 0.04, 0, 0.19, 0.23], [0.16, -0.36, 0, 0.17, 0.2], [0.3, -0.72, 0, 0.19, 0.19]], ...limb() },
      { id: `foot${side}`, name: `Foot ${side}`, parent: `ankle${side}`, shape: "sphere", radius: 0.2, scale: [1.1, 0.75, 1.2], position: [0.3, -0.72, 0], ...limb() },
    );
    for (const [toe, splay] of [["inner", -24], ["middle", 0], ["outer", 24]] as const) {
      parts.push(
        { id: `toe-${toe}-${side}`, name: `Toe ${toe} ${side}`, parent: `foot${side}`, shape: "loft", rotation: [0, -splay * z, 0], path: [[0, 0, 0, 0.14, 0.13], [0.45, -0.03, 0, 0.12, 0.11], [0.82, -0.07, 0, 0.08, 0.07]], ...limb(3) },
        { name: `Claw ${toe} ${side}`, parent: `toe-${toe}-${side}`, shape: "cone", radius: 0.07, height: 0.3, position: [0.95, -0.1, 0], rotation: [0, 0, -105], color: look.claw, roughness: 0.35 },
      );
    }
    // The small arms.
    parts.push(
      { id: `arm${side}`, name: `Arm ${side}`, parent: "chest", shape: "loft", position: [2.25, -0.52, 0.66 * z], path: [[0, 0, 0, 0.12, 0.14], [0.14, -0.42, 0.04 * z, 0.09, 0.1]], ...limb(3) },
      { id: `forearm${side}`, name: `Forearm ${side}`, parent: `arm${side}`, shape: "loft", position: [0.14, -0.42, 0.04 * z], path: [[0, 0, 0, 0.09, 0.1], [0.36, -0.16, 0, 0.06, 0.07]], ...limb(3) },
      { name: `Hand claw ${side}1`, parent: `forearm${side}`, shape: "cone", radius: 0.035, height: 0.2, position: [0.44, -0.24, 0.04], rotation: [0, 0, -130], color: look.claw },
      { name: `Hand claw ${side}2`, parent: `forearm${side}`, shape: "cone", radius: 0.035, height: 0.2, position: [0.44, -0.24, -0.04], rotation: [0, 0, -130], color: look.claw },
    );
  }
  // The tail: five lengths, each hung from the one before, thinning to a point.
  const girth = [[0.74, 0.86], [0.6, 0.68], [0.45, 0.5], [0.31, 0.34], [0.19, 0.2], [0.06, 0.06]];
  for (let i = 0; i < 5; i += 1) {
    parts.push({
      id: `tail${i + 1}`, name: `Tail ${i + 1}`, parent: i ? `tail${i}` : "hips", shape: "loft", position: i ? [-1.55, 0.02, 0] : [-0.85, 0.02, 0],
      path: [[0.05, 0, 0, girth[i][0], girth[i][1]], [-0.78, 0.01, 0, (girth[i][0] + girth[i + 1][0]) / 2, (girth[i][1] + girth[i + 1][1]) / 2], [-1.55, 0.02, 0, girth[i + 1][0], girth[i + 1][1]]].map((point) => point.map(r2)),
      ...hide(look.skin, 3),
    });
  }
  // A low ridge of scutes down the back.
  if (painted) {
    for (let i = 0; i < 9; i += 1) {
      parts.push({ name: `Scute ${i + 1}`, parent: i < 3 ? "hips" : "chest", shape: "cone", radius: 0.1, height: 0.16, position: i < 3 ? [r2(-0.7 + i * 0.6), 1.06, 0] : [r2(0.35 + (i - 3) * 0.42), r2(1.14 + (i - 3) * 0.012), 0], color: look.back, roughness: 0.7 });
    }
  }
  return parts;
}

// ---------------------------------------------------------------------------------------------
// Movement. A cycle is written as four moments (a quarter of it apart); the right leg plays the
// left leg's half a cycle later.

type Cycle = [number[], number[], number[], number[]];
/** Rotation keys for one cycle of `duration` seconds, started `phase` of a cycle in. */
function cycle(duration: number, moments: Cycle, phase = 0): Key[] {
  const shift = Math.round(phase * 4);
  return [0, 1, 2, 3, 4].map((step) => {
    const [x, y, z] = moments[(step + 4 - shift) % 4];
    return [r2((step * duration) / 4), x, y, z];
  });
}
const rz = (a: number, b: number, c: number, d: number): Cycle => [[0, 0, a], [0, 0, b], [0, 0, c], [0, 0, d]];
const ry = (a: number, b: number, c: number, d: number): Cycle => [[0, a, 0], [0, b, 0], [0, c, 0], [0, d, 0]];
const hold = (duration: number, x: number, y: number, z: number): Key[] => [[0, x, y, z], [duration, x, y, z]];

interface Gait { duration: number; lift: number; drop: number; pitch: number; thigh: number[]; shin: number[]; ankle: number[]; foot: number[]; neck: number; head: number; sway: number; step: string }
function gait(id: string, name: string, g: Gait) {
  const d = g.duration;
  const legs = (["L", "R"] as const).flatMap((side, index) => [
    { part: `thigh${side}`, rotation: cycle(d, rz(g.thigh[0], g.thigh[1], g.thigh[2], g.thigh[3]), index / 2) },
    { part: `shin${side}`, rotation: cycle(d, rz(g.shin[0], g.shin[1], g.shin[2], g.shin[3]), index / 2) },
    { part: `ankle${side}`, rotation: cycle(d, rz(g.ankle[0], g.ankle[1], g.ankle[2], g.ankle[3]), index / 2) },
    { part: `foot${side}`, rotation: cycle(d, rz(g.foot[0], g.foot[1], g.foot[2], g.foot[3]), index / 2) },
  ]);
  const y = HIP - g.drop;
  return {
    id, name, duration: d, loop: true,
    tracks: [
      { part: "hips", position: [0, 1, 2, 3, 4].map((step) => [r2((step * d) / 4), 0, r2(y + (step % 2 ? g.lift : -g.lift)), 0] as Key), rotation: cycle(d, [[2, 3, g.pitch], [0, 0, g.pitch - 1], [-2, -3, g.pitch], [0, 0, g.pitch - 1]]) },
      ...legs,
      { part: "chest", rotation: cycle(d, [[0, -3, 1], [0, 0, 0], [0, 3, 1], [0, 0, 0]]) },
      { part: "neck", rotation: cycle(d, rz(g.neck - 3, g.neck + 2, g.neck - 3, g.neck + 2)) },
      { part: "head", rotation: cycle(d, [[0, -2, g.head + 2], [0, 0, g.head - 2], [0, 2, g.head + 2], [0, 0, g.head - 2]]) },
      { part: "jaw", rotation: cycle(d, rz(-4, -7, -4, -7)) },
      ...[1, 2, 3, 4, 5].map((n) => ({ part: `tail${n}`, rotation: cycle(d, ry(g.sway, 0, -g.sway, 0), ((n - 1) % 4) / 4).map(([t, , yaw]) => [t, 0, yaw, n === 1 ? -g.pitch * 0.7 - 2 : -2] as Key) })),
      { part: "armL", rotation: cycle(d, rz(8, 0, -8, 0)) },
      { part: "armR", rotation: cycle(d, rz(-8, 0, 8, 0)) },
    ],
    events: [{ at: 0.02, sound: g.step }, { at: r2(d / 2 + 0.02), sound: g.step }],
  };
}

function trexAnimations(withSound: boolean) {
  const sound = <T,>(events: T[]) => (withSound ? events : []);
  const idle = {
    id: "idle", name: "Idle", duration: 4, loop: true,
    tracks: [
      { part: "hips", position: [[0, 0, HIP, 0], [2, 0, HIP - 0.05, 0], [4, 0, HIP, 0]] },
      { part: "chest", rotation: [[0, 0, 0, 0], [2, 0, 0, 1.5], [4, 0, 0, 0]] },
      { part: "neck", rotation: [[0, 0, 0, 0], [1.3, 0, 10, 4], [2.6, 0, -8, 2], [4, 0, 0, 0]] },
      { part: "head", rotation: [[0, 0, 0, 0], [1.3, 0, 12, -3], [2.6, 0, -10, 2], [4, 0, 0, 0]] },
      { part: "jaw", rotation: [[0, 0, 0, -3], [2, 0, 0, -9], [4, 0, 0, -3]] },
      ...[1, 2, 3, 4, 5].map((n) => ({ part: `tail${n}`, rotation: [[0, 0, 5, -2], [2, 0, -5, -2], [4, 0, 5, -2]] })),
      { part: "armL", rotation: [[0, 0, 0, 0], [2, 0, 0, 10], [4, 0, 0, 0]] },
      { part: "armR", rotation: [[0, 0, 0, 6], [2, 0, 0, -4], [4, 0, 0, 6]] },
    ],
    events: sound([{ at: 1.2, sound: "growl" }]),
  };
  const walk = gait("walk", "Walk", { duration: 1.6, lift: 0.07, drop: 0.06, pitch: -2, thigh: [26, 2, -24, 10], shin: [4, -6, 6, -44], ankle: [8, 0, -22, 26], foot: [10, 0, 18, -16], neck: 0, head: 0, sway: 7, step: "step" });
  const run = gait("run", "Run", { duration: 0.84, lift: 0.13, drop: 0.16, pitch: -7, thigh: [38, 4, -34, 16], shin: [-4, -14, 4, -66], ankle: [14, 4, -30, 36], foot: [12, 0, 24, -22], neck: -6, head: 6, sway: 10, step: "step" });
  const sneak = gait("sneak", "Sneak", { duration: 2.6, lift: 0.03, drop: 0.5, pitch: -9, thigh: [40, 22, -4, 26], shin: [-24, -30, -18, -58], ankle: [16, 12, -8, 32], foot: [8, 0, 14, -12], neck: -22, head: 14, sway: 3, step: "softstep" });
  const attack = {
    id: "attack", name: "Attack", duration: 1.6, loop: false,
    tracks: [
      { part: "hips", position: [[0, 0, HIP, 0], [0.45, -0.35, HIP + 0.08, 0], [0.8, 1.25, HIP - 0.42, 0], [1.1, 1.1, HIP - 0.3, 0], [1.6, 0, HIP, 0]], rotation: [[0, 0, 0, 0], [0.45, 0, 0, 9], [0.8, 0, 0, -15], [1.1, 0, 0, -10], [1.6, 0, 0, 0]] },
      { part: "neck", rotation: [[0, 0, 0, 0], [0.45, 0, 0, 22], [0.8, 0, 0, -20], [1.1, 0, 0, -6], [1.6, 0, 0, 0]] },
      { part: "head", rotation: [[0, 0, 0, 0], [0.45, 0, 0, 10], [0.8, 0, 0, -8], [1.6, 0, 0, 0]] },
      { part: "jaw", rotation: [[0, 0, 0, -3], [0.45, 0, 0, -40], [0.76, 0, 0, -42], [0.86, 0, 0, 2], [1.6, 0, 0, -3]] },
      { part: "thighL", rotation: [[0, 0, 0, 0], [0.45, 0, 0, -8], [0.8, 0, 0, 34], [1.6, 0, 0, 0]] },
      { part: "shinL", rotation: [[0, 0, 0, 0], [0.45, 0, 0, -6], [0.8, 0, 0, -30], [1.6, 0, 0, 0]] },
      { part: "thighR", rotation: [[0, 0, 0, 0], [0.45, 0, 0, 6], [0.8, 0, 0, -30], [1.6, 0, 0, 0]] },
      { part: "shinR", rotation: [[0, 0, 0, 0], [0.45, 0, 0, -8], [0.8, 0, 0, 4], [1.6, 0, 0, 0]] },
      { part: "ankleR", rotation: [[0, 0, 0, 0], [0.8, 0, 0, -18], [1.6, 0, 0, 0]] },
      ...[1, 2, 3].map((n) => ({ part: `tail${n}`, rotation: [[0, 0, 0, -2], [0.45, 0, 4, 6], [0.8, 0, -6, -12], [1.6, 0, 0, -2]] })),
      { part: "armL", rotation: [[0, 0, 0, 0], [0.8, 0, 0, 40], [1.6, 0, 0, 0]] },
      { part: "armR", rotation: [[0, 0, 0, 0], [0.8, 0, 0, 40], [1.6, 0, 0, 0]] },
    ],
    events: sound([{ at: 0.05, sound: "growl" }, { at: 0.8, sound: "bite" }, { at: 0.82, sound: "step" }]),
  };
  const roar = {
    id: "roar", name: "Roar", duration: 3, loop: false,
    tracks: [
      { part: "hips", position: [[0, 0, HIP, 0], [0.5, 0, HIP - 0.25, 0], [2.4, 0, HIP - 0.2, 0], [3, 0, HIP, 0]], rotation: [[0, 0, 0, 0], [0.5, 0, 0, -8], [2.4, 0, 0, -6], [3, 0, 0, 0]] },
      { part: "thighL", rotation: [[0, 0, 0, 0], [0.5, 0, 0, 18], [2.4, 0, 0, 18], [3, 0, 0, 0]] },
      { part: "shinL", rotation: [[0, 0, 0, 0], [0.5, 0, 0, -18], [2.4, 0, 0, -18], [3, 0, 0, 0]] },
      { part: "thighR", rotation: [[0, 0, 0, 0], [0.5, 0, 0, -6], [2.4, 0, 0, -6], [3, 0, 0, 0]] },
      { part: "neck", rotation: [[0, 0, 0, 0], [0.5, 0, 0, 14], [0.9, 0, 10, 10], [1.6, 0, -10, 12], [2.4, 0, 0, 12], [3, 0, 0, 0]] },
      { part: "head", rotation: [[0, 0, 0, 0], [0.5, 0, 0, 16], [0.9, 4, 6, 14], [1.6, -4, -6, 18], [2.4, 0, 0, 14], [3, 0, 0, 0]] },
      { part: "jaw", rotation: [[0, 0, 0, -3], [0.45, 0, 0, -44], [1, 0, 0, -48], [1.6, 0, 0, -42], [2.3, 0, 0, -46], [2.8, 0, 0, -3], [3, 0, 0, -3]] },
      { part: "tongue", rotation: [[0, 0, 0, 0], [0.6, 0, 0, 8], [1.2, 0, 4, 2], [1.8, 0, -4, 8], [2.6, 0, 0, 0], [3, 0, 0, 0]] },
      ...[1, 2, 3, 4, 5].map((n) => ({ part: `tail${n}`, rotation: [[0, 0, 0, -2], [0.5, 0, 0, 5], [1.2, 0, 4, 6], [1.9, 0, -4, 6], [3, 0, 0, -2]] })),
      { part: "armL", rotation: [[0, 0, 0, 0], [0.5, 0, 0, 35], [2.4, 0, 0, 30], [3, 0, 0, 0]] },
      { part: "armR", rotation: [[0, 0, 0, 0], [0.5, 0, 0, 35], [2.4, 0, 0, 30], [3, 0, 0, 0]] },
    ],
    events: sound([{ at: 0.4, sound: "roar" }]),
  };
  const eat = {
    id: "eat", name: "Eat", duration: 3.2, loop: true,
    tracks: [
      { part: "hips", position: hold(3.2, 0.2, HIP - 0.62, 0), rotation: [[0, 0, 0, -20], [1.6, 0, 0, -17], [3.2, 0, 0, -20]] },
      { part: "thighL", rotation: hold(3.2, 0, 0, 44) },
      { part: "shinL", rotation: hold(3.2, 0, 0, -40) },
      { part: "ankleL", rotation: hold(3.2, 0, 0, 14) },
      { part: "thighR", rotation: hold(3.2, 0, 0, 30) },
      { part: "shinR", rotation: hold(3.2, 0, 0, -34) },
      { part: "ankleR", rotation: hold(3.2, 0, 0, 22) },
      { part: "chest", rotation: hold(3.2, 0, 0, -6) },
      { part: "neck", rotation: [[0, 0, 0, -44], [0.8, 0, 6, -40], [1.6, 0, 0, -22], [2.4, 0, -6, -40], [3.2, 0, 0, -44]] },
      { part: "head", rotation: [[0, 0, 0, -6], [0.8, 0, 4, 2], [1.6, 0, 0, 16], [2.4, 0, -4, 2], [3.2, 0, 0, -6]] },
      { part: "jaw", rotation: [[0, 0, 0, -30], [0.35, 0, 0, 0], [0.8, 0, 0, -26], [1.15, 0, 0, 0], [1.6, 0, 0, -8], [2.1, 0, 0, -28], [2.45, 0, 0, 0], [3.2, 0, 0, -30]] },
      ...[1, 2, 3, 4, 5].map((n) => ({ part: `tail${n}`, rotation: [[0, 0, 3, n === 1 ? 14 : 2], [1.6, 0, -3, n === 1 ? 14 : 2], [3.2, 0, 3, n === 1 ? 14 : 2]] })),
    ],
    events: sound([{ at: 0.35, sound: "chomp" }, { at: 1.15, sound: "chomp" }, { at: 2.45, sound: "chomp" }]),
  };
  const withEvents = (clip: ReturnType<typeof gait>) => ({ ...clip, events: sound(clip.events) });
  return [idle, withEvents(walk), withEvents(run), withEvents(sneak), attack, roar, eat];
}

// ---------------------------------------------------------------------------------------------
// The island: sand, palms, rocks, a far volcano and clouds. All of it is scenery, so it is drawn
// around the animal and left out of the files the animal is saved as.

function island(): Part[] {
  const parts: Part[] = [
    { name: "Beach", scenery: true, shape: "lathe", profile: [[0, 0.02], [9, 0], [15, -0.25], [21, -0.9], [27, -2.2]], color: "#ead9aa", color2: "#cdb681", pattern: "noise", pattern_scale: 24, roughness: 1 },
    { name: "Wet sand", scenery: true, shape: "lathe", profile: [[13.5, -0.12], [17.5, -0.5], [22, -1.05]], color: "#cdb785", roughness: 0.55 },
    { name: "Grass", scenery: true, shape: "lathe", profile: [[0, 0.05], [5, 0.04], [8, 0.01]], position: [-7, 0, -8], color: "#6c9a4a", color2: "#3f6f2c", pattern: "noise", pattern_scale: 20, roughness: 1 },
    { name: "Volcano", scenery: true, shape: "cone", radius: 60, height: 46, position: [-210, 20, -150], color: "#5d7466", color2: "#3f5548", pattern: "noise", pattern_scale: 6, roughness: 1 },
    { name: "Far island", scenery: true, shape: "sphere", radius: 30, scale: [2.4, 0.3, 1.2], position: [160, -1, -240], color: "#6e8f6b", roughness: 1 },
  ];
  const palms: [number, number, number, number][] = [[-9, -9, 30, 1], [-13, -4, 150, 0.85], [-5, -13, 250, 1.1], [-15, -12, 80, 0.95], [9, -13, 200, 0.9], [-11, 9, 310, 0.8]];
  palms.forEach(([x, z, yaw, tall], index) => {
    const id = `palm${index + 1}`;
    const top = [1.9 * tall, 7.4 * tall, 0];
    parts.push({ id, name: `Palm ${index + 1}`, scenery: true, shape: "loft", position: [x, -0.1, z], rotation: [0, yaw, 0], path: [[0, 0, 0, 0.34, 0.34], [0.3 * tall, 2.6 * tall, 0, 0.26, 0.26], [1 * tall, 5.2 * tall, 0, 0.22, 0.22], [...top, 0.18, 0.18]].map((point) => point.map(r2)), color: "#8a6a45", color2: "#4d3922", pattern: "noise", pattern_scale: 6, roughness: 0.95 });
    for (let leaf = 0; leaf < 8; leaf += 1) {
      parts.push({ name: `Palm ${index + 1} frond ${leaf + 1}`, parent: id, scenery: true, shape: "loft", position: top.map(r2), rotation: [0, leaf * 45 + index * 13, leaf % 2 ? 14 : -4], path: [[0, 0, 0, 0.16, 0.05], [1.5, 0.35, 0, 0.6, 0.04], [3, -0.35, 0, 0.42, 0.03], [4.1, -1.5, 0, 0.1, 0.02]], color: leaf % 2 ? "#3f8f3a" : "#2f7a35", roughness: 0.75 });
    }
    parts.push({ name: `Palm ${index + 1} coconuts`, parent: id, scenery: true, shape: "sphere", radius: 0.24, position: [r2(top[0] - 0.1), r2(top[1] - 0.25), 0.18], color: "#4a3622" });
  });
  const rocks: [number, number, number][] = [[7, 8, 1.3], [9.5, 6.5, 0.8], [-3, 11, 1], [13, -3, 1.5], [-16, 2, 1.1], [4, -11, 0.9]];
  rocks.forEach(([x, z, size], index) => parts.push({ name: `Rock ${index + 1}`, scenery: true, shape: "sphere", radius: size, scale: [1.3, 0.62, 1], position: [x, size * 0.2, z], rotation: [0, index * 50, 8], color: "#878b90", color2: "#4f5357", pattern: "noise", pattern_scale: 5, roughness: 0.95 }));
  const bushes: [number, number, number][] = [[-8, -6, 1.2], [-10.5, -7.5, 0.9], [-4, -10, 1], [-13, -8, 1.3], [-12, 6, 1], [7, -12, 1.1]];
  bushes.forEach(([x, z, size], index) => parts.push({ name: `Bush ${index + 1}`, scenery: true, shape: "sphere", radius: size, scale: [1.2, 0.8, 1.1], position: [x, size * 0.5, z], color: index % 2 ? "#3c8a45" : "#2f7440", color2: "#1d4a27", pattern: "noise", pattern_scale: 8, roughness: 1 }));
  // Each cloud is three soft lumps, far off and low over the sea.
  const clouds: [number, number, number, number][] = [[-300, 70, -520, 30], [-40, 96, -640, 26], [210, 64, -560, 34], [470, 84, -360, 28], [-560, 66, -160, 32]];
  clouds.forEach(([x, y, z, size], index) => {
    for (const [dx, dy, grow] of [[0, 0, 1], [-1.1, -0.18, 0.72], [1.15, -0.12, 0.8]]) {
      parts.push({ name: `Cloud ${index + 1}`, scenery: true, shape: "sphere", radius: r2(size * grow), scale: [1.5, 0.62, 1], position: [r2(x + dx * size), r2(y + dy * size), z], color: "#f7f9fb", roughness: 1 });
    }
  });
  return parts;
}

const SCENE = { sky: ["#2f7fd0", "#bfe4f2"], sun: [5, 7, 4], shadows: true, water: { level: -0.75, color: "#1596b3" }, haze: 0.25, light: 1 };
const CAMERA = { from: [12, 3.3, 11], to: [0.6, 2.9, 0] };

const SOUNDS = [
  { id: "step", name: "Footfall", layers: [
    { wave: "sine", from: 95, to: 36, length: 0.34, volume: 0.95, attack: 0.004, release: 0.26 },
    { wave: "noise", from: 300, to: 120, length: 0.22, volume: 0.45, attack: 0.002, release: 0.18, filter: { type: "lowpass", from: 520, to: 140 } },
  ] },
  { id: "softstep", name: "Soft footfall", layers: [
    { wave: "sine", from: 80, to: 40, length: 0.22, volume: 0.4, attack: 0.01, release: 0.18 },
    { wave: "noise", from: 240, to: 140, length: 0.16, volume: 0.14, attack: 0.01, release: 0.12, filter: { type: "lowpass", from: 380, to: 160 } },
  ] },
  { id: "growl", name: "Growl", layers: [
    { wave: "sawtooth", from: 74, to: 52, length: 1.3, volume: 0.32, attack: 0.25, release: 0.5, filter: { type: "lowpass", from: 420, to: 240 }, vibrato: { rate: 17, depth: 7 } },
    { wave: "noise", from: 200, to: 150, length: 1.2, volume: 0.1, attack: 0.3, release: 0.5, filter: { type: "bandpass", from: 300, to: 200 } },
  ] },
  { id: "roar", name: "Roar", layers: [
    { wave: "sawtooth", from: 168, to: 62, length: 2.2, volume: 0.5, attack: 0.12, release: 0.8, filter: { type: "lowpass", from: 1500, to: 380 }, vibrato: { rate: 26, depth: 22 } },
    { wave: "square", from: 236, to: 88, start: 0.06, length: 1.9, volume: 0.16, attack: 0.1, release: 0.7, filter: { type: "bandpass", from: 900, to: 360 }, vibrato: { rate: 31, depth: 28 } },
    { wave: "noise", from: 620, to: 240, length: 2.2, volume: 0.36, attack: 0.08, release: 0.9, filter: { type: "bandpass", from: 760, to: 260 } },
    { wave: "sine", from: 62, to: 38, length: 2.3, volume: 0.6, attack: 0.15, release: 0.9 },
  ] },
  { id: "bite", name: "Bite", layers: [
    { wave: "noise", from: 1500, to: 900, length: 0.07, volume: 0.8, attack: 0.001, release: 0.05, filter: { type: "highpass", from: 1400, to: 1400 } },
    { wave: "sine", from: 170, to: 48, length: 0.2, volume: 0.9, attack: 0.002, release: 0.15 },
    { wave: "square", from: 320, to: 120, length: 0.06, volume: 0.25, attack: 0.001, release: 0.04 },
  ] },
  { id: "chomp", name: "Chomp", layers: [
    { wave: "noise", from: 700, to: 300, length: 0.16, volume: 0.5, attack: 0.004, release: 0.12, filter: { type: "lowpass", from: 1100, to: 320 } },
    { wave: "triangle", from: 130, to: 62, length: 0.14, volume: 0.55, attack: 0.003, release: 0.1 },
  ] },
];

/** "Island Hunt": sixteen beats in D minor, low drums under a slow line. */
const MUSIC = {
  name: "Island Hunt", tempo: 104, beats: 16, volume: 0.55,
  tracks: [
    { wave: "kick", volume: 0.8, notes: [0, 1.5, 2.5, 4, 5.5, 6.5, 8, 9.5, 10.5, 12, 13, 13.5, 14.5] },
    { wave: "snare", volume: 0.32, notes: [3, 7, 11, 15, 15.5] },
    { wave: "hat", volume: 0.3, notes: Array.from({ length: 32 }, (_, i) => i / 2) },
    { wave: "triangle", volume: 0.55, notes: [[0, "D2", 1.5], [1.5, "D2", 0.5], [2, "F2", 1], [3, "D2", 1], [4, "D2", 1.5], [5.5, "C2", 0.5], [6, "A1", 2], [8, "Bb1", 1.5], [9.5, "Bb1", 0.5], [10, "D2", 1], [11, "Bb1", 1], [12, "A1", 1.5], [13.5, "A1", 0.5], [14, "C2", 1], [15, "C#2", 1]] },
    { wave: "sawtooth", volume: 0.1, notes: [[0, "D4", 3], [3, "F4", 1], [4, "E4", 2], [6, "A3", 2], [8, "Bb3", 3], [11, "D4", 1], [12, "C#4", 2], [14, "E4", 1], [15, "A4", 1]] },
    { wave: "sine", volume: 0.2, notes: [[0, "A3", 4], [0, "D3", 4], [4, "A3", 4], [4, "E3", 4], [8, "F3", 4], [8, "Bb2", 4], [12, "E3", 4], [12, "A2", 4]] },
  ],
};

/** The model as it stands after each step of the job. */
export const trexStages = {
  blockout: trexBlockout,
  sculpt: () => ({ units: "m", detail: "high", ground: true, camera: CAMERA, note: "Sculpt: 78 solids hung from one another, hips first. Wireframe shows the triangles.", parts: trexParts(CLAY_LOOK) }),
  rig: () => ({ units: "m", detail: "high", ground: true, camera: CAMERA, note: "Seven movements on 27 joints. Walk, run and sneak loop in place, so the game moves the animal.", parts: trexParts(CLAY_LOOK), animations: trexAnimations(false) }),
  paint: () => ({ units: "m", detail: "high", camera: CAMERA, scene: SCENE, note: "Scaled hide, a pale belly, amber eyes. The island is scenery: drawn here, left out of the saved model.", parts: [...trexParts(SKIN_LOOK), ...island()], animations: trexAnimations(false) }),
  sound: () => ({ units: "m", detail: "high", camera: CAMERA, scene: SCENE, note: "Six sounds tied to the moments they belong to, and a sixteen-beat loop of music.", parts: [...trexParts(SKIN_LOOK), ...island()], animations: trexAnimations(true), sounds: SOUNDS, music: MUSIC }),
};
export type TrexStage = keyof typeof trexStages;
