// The face of a character: large eyes that look, blink and well up, brows, and a mouth that
// smiles, trembles and speaks. An AI gives colours, a few proportions and the name of a mood;
// every line is drawn here, on a sheet laid over the front of the head (model-build.ts).
import { FACE_MOODS, type FaceMood, type FaceStyle, type SpokenShape } from "./genui.mjs";

export interface FaceState {
  mood: FaceMood;
  /** The mood before this one, and how far the change has come, 0 to 1. */
  was: FaceMood;
  mix: number;
  /** 0 is open and 1 is shut. */
  blink: number;
  /** What the mouth is saying, or an empty string when it is only in its mood. */
  mouth: SpokenShape | "";
  /** Where the eyes look: right and up are positive, each -1 to 1. */
  look: [number, number];
}
export const RESTING: FaceState = { mood: "neutral", was: "neutral", mix: 1, blink: 0, mouth: "", look: [0, 0] };

/** One mood as numbers, so one can turn into the next. */
interface Pose {
  /** How far the upper lid is up, and how far the lower lid is pushed up by the cheek. */
  open: number; squint: number;
  /** The lid's slope: above 0 the outer corner drops, below 0 the inner one does. */
  slope: number;
  iris: number; shine: number;
  /** Brows: how high, and their slope (above 0 the inner end is up, as in worry). */
  brow: number; frown: number;
  /** Shut in an arch, as when laughing. */
  arch: number;
  /** The mouth: its width, how far open, and its curve (up at the corners above 0). */
  wide: number; gape: number; curve: number; wobble: number;
  blush: number; tears: number; pale: number;
}
const BASE: Pose = { open: 1, squint: 0, slope: 0, iris: 1, shine: 1, brow: 0, frown: 0, arch: 0, wide: 0.2, gape: 0, curve: 0.25, wobble: 0, blush: 0.35, tears: 0, pale: 0 };
const MOODS: Record<FaceMood, Partial<Pose>> = {
  neutral: {},
  gentle: { open: 0.88, squint: 0.16, slope: 0.08, brow: 0.06, frown: 0.12, wide: 0.24, curve: 0.75, blush: 0.6 },
  happy: { open: 1.02, squint: 0.12, brow: 0.12, wide: 0.32, gape: 0.42, curve: 1, blush: 0.75, shine: 1.12 },
  joy: { open: 0.02, arch: 1, brow: 0.16, wide: 0.38, gape: 0.56, curve: 1, blush: 1 },
  sad: { open: 0.74, slope: 0.3, brow: -0.02, frown: 0.62, wide: 0.17, curve: -0.6, blush: 0.25, shine: 1.15 },
  crying: { open: 0.78, squint: 0.16, slope: 0.3, brow: 0.02, frown: 0.8, wide: 0.24, gape: 0.18, curve: -0.75, wobble: 1, blush: 0.7, tears: 1, shine: 1.3 },
  worried: { open: 0.98, slope: 0.14, iris: 0.92, brow: 0.08, frown: 0.6, wide: 0.17, gape: 0.12, curve: -0.4, blush: 0.2 },
  afraid: { open: 1.12, slope: 0.1, iris: 0.74, brow: 0.16, frown: 0.85, wide: 0.23, gape: 0.3, curve: -0.55, wobble: 0.8, blush: 0, pale: 0.9 },
  surprised: { open: 1.16, iris: 0.8, brow: 0.3, frown: 0.1, wide: 0.13, gape: 0.42, curve: 0, blush: 0.3 },
  determined: { open: 0.84, slope: -0.28, squint: 0.08, brow: -0.1, frown: -0.62, wide: 0.24, curve: 0.18, blush: 0.4 },
  angry: { open: 0.8, slope: -0.4, squint: 0.14, brow: -0.14, frown: -0.95, wide: 0.27, gape: 0.3, curve: -0.6, blush: 0.4 },
  awe: { open: 1.14, iris: 1.12, shine: 1.55, brow: 0.24, frown: 0.18, wide: 0.17, gape: 0.26, curve: 0.55, blush: 0.9 },
  calm: { open: 0, brow: 0.04, frown: 0.08, wide: 0.2, curve: 0.6, blush: 0.45 },
};
/** A speaking mouth: how wide and how far open each sound is. */
const SPOKEN: Record<SpokenShape, [number, number]> = { a: [0.26, 0.52], i: [0.3, 0.16], u: [0.12, 0.24], e: [0.27, 0.32], o: [0.17, 0.44], m: [0.18, 0] };

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const poseOf = (state: FaceState): Pose => {
  const to = { ...BASE, ...MOODS[state.mood] };
  if (state.mix >= 1 || state.was === state.mood) return to;
  const from = { ...BASE, ...MOODS[state.was] };
  return Object.fromEntries((Object.keys(BASE) as (keyof Pose)[]).map((key) => [key, lerp(from[key], to[key], state.mix)])) as unknown as Pose;
};

/** Two states with the same key are the same picture. */
export const faceKey = (state: FaceState) => [state.mood, state.mix >= 1 ? "" : state.was, state.mix.toFixed(2), state.blink.toFixed(1), state.mouth, state.look.map((n) => n.toFixed(2)).join()].join("|");

const WIDTH = 1536;
export function faceCanvas(ratio: number) {
  const canvas = document.createElement("canvas");
  canvas.width = WIDTH;
  canvas.height = Math.max(64, Math.min(4096, Math.round(WIDTH * ratio)));
  return canvas;
}

const parse = (hex: string) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
/** A colour moved towards another one. */
const blend = (a: string, b: string, t: number, alpha = 1) => { const from = parse(a), to = parse(b); return `rgba(${from.map((c, i) => Math.round(lerp(c, to[i], t))).join()},${alpha})`; };

type Point = [number, number];
type Pen = CanvasRenderingContext2D;

/** A brush stroke through a quadratic curve that is thickest where `belly` says and pointed at its ends. */
function brush(pen: Pen, from: Point, bend: Point, to: Point, thick: number, belly = 0.5, blunt = 0) {
  const left: Point[] = [], right: Point[] = [];
  for (let n = 0; n <= 24; n += 1) {
    const t = n / 24, u = 1 - t;
    const x = u * u * from[0] + 2 * u * t * bend[0] + t * t * to[0], y = u * u * from[1] + 2 * u * t * bend[1] + t * t * to[1];
    const dx = 2 * u * (bend[0] - from[0]) + 2 * t * (to[0] - bend[0]), dy = 2 * u * (bend[1] - from[1]) + 2 * t * (to[1] - bend[1]);
    const length = Math.hypot(dx, dy) || 1;
    const swell = t < belly ? t / belly : (1 - t) / (1 - belly);
    const half = (thick / 2) * (blunt + (1 - blunt) * Math.sin((Math.PI / 2) * Math.max(0, swell)));
    left.push([x - (dy / length) * half, y + (dx / length) * half]);
    right.push([x + (dy / length) * half, y - (dx / length) * half]);
  }
  pen.beginPath();
  for (const [x, y] of [...left, ...right.reverse()]) pen.lineTo(x, y);
  pen.closePath();
  pen.fill();
}

/** Draws the face. Everything is measured in half head widths, from the middle of the face at the height of the eyes. */
export function paintFace(canvas: HTMLCanvasElement, style: FaceStyle, state: FaceState) {
  const pen = canvas.getContext("2d");
  if (!pen) return;
  const pose = poseOf(state);
  const unit = canvas.width / 2;
  pen.setTransform(1, 0, 0, 1, 0, 0);
  pen.clearRect(0, 0, canvas.width, canvas.height);
  // Up is negative on a canvas; `y` below is upwards from the eyes.
  pen.setTransform(unit, 0, 0, unit, unit, canvas.height * (1 - style.height));
  pen.lineCap = pen.lineJoin = "round";
  const spark = style.shape === "bead";
  const mouthAt = -style.mouth;

  if (pose.pale > 0.01) {
    const wash = pen.createLinearGradient(0, -0.75, 0, 0.1);
    wash.addColorStop(0, `rgba(70,92,170,${0.42 * pose.pale})`);
    wash.addColorStop(1, "rgba(70,92,170,0)");
    pen.fillStyle = wash;
    pen.fillRect(-1.2, -1.4, 2.4, 1.6);
  }
  if (style.blush && pose.blush > 0.01) {
    for (const side of [-1, 1]) {
      const x = side * (style.gap + 0.14), y = 0.34 * style.size;
      pen.save();
      pen.translate(x, y);
      pen.scale(1, 0.55);
      const glow = pen.createRadialGradient(0, 0, 0, 0, 0, 0.26);
      glow.addColorStop(0, blend(style.blush, style.blush, 0, 0.62 * pose.blush));
      glow.addColorStop(1, blend(style.blush, style.blush, 0, 0));
      pen.fillStyle = glow;
      pen.fillRect(-0.3, -0.3, 0.6, 0.6);
      pen.restore();
      if (pose.blush > 0.65) {
        pen.fillStyle = blend(style.blush, "#a02840", 0.35, (pose.blush - 0.65) * 1.7);
        for (const n of [-1, 0, 1]) brush(pen, [x + n * 0.07 + 0.022, y - 0.04], [x + n * 0.07, y], [x + n * 0.07 - 0.022, y + 0.04], 0.016);
      }
    }
  }
  for (const side of [-1, 1] as const) {
    if (spark) bead(pen, style, pose, state, side);
    else eye(pen, style, pose, state, side);
  }
  if (!spark) {
    for (const side of [-1, 1]) {
      // Brows: a tapered stroke whose inner end rises in worry and falls in anger.
      const s = style.size, y = -(0.4 * s + 0.085 + pose.brow * 0.28);
      const inner: Point = [side * (style.gap - 0.2 * s), y - pose.frown * 0.13 + 0.02], outer: Point = [side * (style.gap + 0.27 * s), y + pose.frown * 0.1 + 0.05];
      pen.fillStyle = style.brows;
      brush(pen, inner, [side * (style.gap + 0.04), y - 0.07 - Math.abs(pose.frown) * 0.01], outer, 0.055 * style.brow, 0.3, 0.25);
    }
    // A nose is a touch of shade, no more.
    pen.fillStyle = blend(style.skin, "#8a3a3a", 0.42, 0.9);
    brush(pen, [0.012, -mouthAt * 0.5], [0.045, -mouthAt * 0.5 + 0.045], [-0.008, -mouthAt * 0.5 + 0.055], 0.022);
  }
  mouth(pen, style, pose, state, -mouthAt);
  if (style.freckles && !spark) {
    pen.fillStyle = blend(style.skin, "#9a4a30", 0.5, 0.8);
    for (const side of [-1, 1]) for (const [x, y] of [[0.02, 0.3], [0.1, 0.33], [0.06, 0.38], [0.18, 0.3], [0.15, 0.38]] as Point[]) { pen.beginPath(); pen.arc(side * (style.gap - 0.1 + x), y * style.size, 0.011, 0, 7); pen.fill(); }
  }
}

function eye(pen: Pen, style: FaceStyle, pose: Pose, state: FaceState, side: -1 | 1) {
  const s = style.size;
  const sharp = style.shape === "sharp" ? 1 : 0, soft = style.shape === "soft" ? 1 : 0;
  const shut = state.blink;
  const open = pose.open * (1 - shut);
  // In this frame the nose is at the left and the ear at the right, for both eyes.
  pen.save();
  pen.translate(side * style.gap, 0);
  pen.scale(side, 1);
  const wide = 0.25 * s, tall = (0.315 - 0.05 * sharp) * s;
  const low = 0.225 * s - pose.squint * 0.16 * s;
  const innerY = 0.03 * s - pose.slope * 0.13 * s, outerY = -0.015 * s + pose.slope * 0.16 * s - sharp * 0.05 * s;
  const lash = style.lines;
  if (pose.arch > 0.5 || open < 0.14) {
    // Shut: an arch when laughing, a hammock when calm or blinking.
    const up = pose.arch > 0.5;
    const y = up ? 0.09 * s : low * 0.62;
    pen.fillStyle = lash;
    brush(pen, [-wide * 1.02, y + (up ? 0.05 * s : -0.07 * s)], [0, y + (up ? -0.3 * s : 0.13 * s)], [wide * 1.12, y + (up ? 0.03 * s : -0.09 * s)], 0.062 * s, 0.6, 0.25);
    for (const n of up ? [] : [0.72, 1]) brush(pen, [wide * n, y - 0.05 * s * n], [wide * (n + 0.08), y + 0.01 * s], [wide * (n + 0.2), y + 0.03 * s], 0.026 * s, 0.2, 0.3);
    pen.restore();
    return;
  }
  const top = lerp(low * 0.7, -tall, Math.min(1.2, open));
  const upper = (offset: number) => {
    // The upper lid from the inner corner, over a crest nearer the nose, down to the outer corner.
    pen.bezierCurveTo(-wide * 0.86, top - offset + (sharp ? 0.07 * s : 0), -wide * (0.3 - 0.15 * soft), top * 1.12 - offset, wide * 0.18, top * 1.02 - offset + pose.slope * 0.02);
    pen.bezierCurveTo(wide * 0.66, top * 0.9 - offset + pose.slope * 0.05, wide * 0.98, outerY - 0.13 * s * open - offset * 0.5, wide * 1.02, outerY);
  };
  const opening = () => {
    pen.beginPath();
    pen.moveTo(-wide, innerY);
    upper(0);
    pen.bezierCurveTo(wide * 0.98, low * 0.72, wide * 0.55, low * 1.04, 0.02 * s, low * 1.05);
    pen.bezierCurveTo(-wide * 0.55, low * 1.04, -wide * 0.92, low * 0.66, -wide, innerY);
    pen.closePath();
  };
  pen.save();
  opening();
  const white = pen.createLinearGradient(0, top, 0, low);
  white.addColorStop(0, "#c3c8e4");
  white.addColorStop(0.42, "#f7f8ff");
  white.addColorStop(1, "#ffffff");
  pen.fillStyle = white;
  pen.fill();
  pen.clip();
  // The iris is tall and nearly fills the eye; it goes where the character looks.
  const x = state.look[0] * side * 0.085 * s - 0.012 * s, y = -0.045 * s - state.look[1] * 0.07 * s;
  const rx = 0.198 * s * pose.iris, ry = 0.272 * s * pose.iris;
  const ink = blend(style.eyes, "#0a0618", 0.72), deep = blend(style.eyes, "#140a28", 0.45), light = style.glint;
  const ring = pen.createLinearGradient(0, y - ry, 0, y + ry);
  ring.addColorStop(0, ink);
  ring.addColorStop(0.34, deep);
  ring.addColorStop(0.62, style.eyes);
  ring.addColorStop(1, light);
  pen.fillStyle = ink;
  pen.beginPath(); pen.ellipse(x, y, rx, ry, 0, 0, 7); pen.fill();
  pen.fillStyle = ring;
  pen.beginPath(); pen.ellipse(x, y, rx * 0.89, ry * 0.93, 0, 0, 7); pen.fill();
  // Light gathered at the bottom of the iris, and rays towards the pupil.
  pen.save();
  pen.beginPath(); pen.ellipse(x, y, rx * 0.86, ry * 0.9, 0, 0, 7); pen.clip();
  pen.strokeStyle = blend(light, "#ffffff", 0.35, 0.5);
  pen.lineWidth = 0.011 * s;
  for (let n = 0; n < 9; n += 1) { const a = (0.16 + (0.68 * n) / 8) * Math.PI; pen.beginPath(); pen.moveTo(x + Math.cos(a) * rx * 0.5, y + Math.sin(a) * ry * 0.52); pen.lineTo(x + Math.cos(a) * rx * 0.82, y + Math.sin(a) * ry * 0.84); pen.stroke(); }
  const pool = pen.createRadialGradient(x, y + ry * 0.62, 0, x, y + ry * 0.62, rx * 0.95);
  pool.addColorStop(0, blend(light, "#ffffff", 0.55, 0.75));
  pool.addColorStop(1, blend(light, "#ffffff", 0.55, 0));
  pen.fillStyle = pool;
  pen.fillRect(x - rx, y - ry, rx * 2, ry * 2);
  pen.restore();
  pen.fillStyle = blend(style.eyes, "#05030c", 0.86);
  pen.beginPath(); pen.ellipse(x, y + 0.012 * s, rx * 0.42 * lerp(1, pose.iris, 0.6), ry * 0.43 * lerp(1, pose.iris, 0.6), 0, 0, 7); pen.fill();
  // The lid's own shade across the top of the eye.
  pen.fillStyle = "rgba(24,16,58,0.34)";
  pen.beginPath();
  pen.moveTo(-wide * 1.2, top - 0.2 * s); pen.lineTo(-wide * 1.2, innerY + 0.01 * s);
  pen.bezierCurveTo(-wide * 0.8, top + 0.11 * s, -wide * 0.2, top + 0.085 * s, wide * 0.3, top + 0.1 * s);
  pen.bezierCurveTo(wide * 0.8, top + 0.14 * s, wide, outerY, wide * 1.2, outerY + 0.05 * s);
  pen.lineTo(wide * 1.2, top - 0.2 * s);
  pen.fill();
  // Two highlights, on the same side of both eyes, as one light makes them.
  const shine = pose.shine;
  pen.fillStyle = "#ffffff";
  const lit = side * -1;
  pen.beginPath(); pen.ellipse(x + lit * rx * 0.36, y - ry * 0.4, 0.062 * s * shine, 0.084 * s * shine, lit * 0.35, 0, 7); pen.fill();
  pen.globalAlpha = 0.92;
  pen.beginPath(); pen.ellipse(x - lit * rx * 0.42, y + ry * 0.42, 0.029 * s * shine, 0.036 * s * shine, 0, 0, 7); pen.fill();
  if (shine > 1.4) {
    pen.beginPath(); pen.ellipse(x + lit * rx * 0.52, y + ry * 0.22, 0.02 * s * shine, 0.024 * s * shine, 0, 0, 7); pen.fill();
    star(pen, x - lit * rx * 0.36, y - ry * 0.12, 0.052 * s);
  }
  pen.globalAlpha = 1;
  if (pose.tears > 0.02) {
    // Water standing on the lower lid.
    pen.fillStyle = `rgba(214,238,255,${0.85 * pose.tears})`;
    pen.beginPath();
    pen.moveTo(-wide, innerY + 0.04 * s);
    pen.bezierCurveTo(-wide * 0.6, low * 0.76, -wide * 0.25, low * 0.6, 0, low * 0.74);
    pen.bezierCurveTo(wide * 0.3, low * 0.86, wide * 0.7, low * 0.5, wide * 1.1, 0.06 * s);
    pen.lineTo(wide * 1.1, low * 1.3); pen.lineTo(-wide * 1.1, low * 1.3);
    pen.fill();
    pen.fillStyle = `rgba(255,255,255,${0.95 * pose.tears})`;
    pen.beginPath(); pen.ellipse(-wide * 0.32, low * 0.8, 0.045 * s, 0.018 * s, 0, 0, 7); pen.fill();
    pen.beginPath(); pen.ellipse(wide * 0.48, low * 0.74, 0.024 * s, 0.013 * s, 0, 0, 7); pen.fill();
  }
  pen.restore();
  // The upper lash line: heavy, heaviest past the middle, with a flick at the outer corner.
  pen.fillStyle = lash;
  const heavy = (0.08 + 0.012 * sharp) * s;
  pen.beginPath();
  pen.moveTo(-wide * 1.03, innerY + 0.012 * s);
  upper(heavy);
  pen.lineTo(wide * 1.3, outerY - 0.05 * s - 0.03 * s * open);
  pen.quadraticCurveTo(wide * 1.14, outerY + 0.012 * s, wide * 1.0, outerY + 0.05 * s);
  pen.bezierCurveTo(wide * 0.93, outerY - 0.12 * s * open, wide * 0.64, top * 0.88 + pose.slope * 0.05 + 0.012 * s, wide * 0.18, top + 0.004 * s);
  pen.bezierCurveTo(-wide * 0.3, top * 1.08, -wide * 0.8, top + 0.02 * s, -wide * 1.03, innerY + 0.012 * s);
  pen.fill();
  if (!sharp) brush(pen, [wide * 0.86, outerY - 0.17 * s * open], [wide * 1.1, outerY - 0.17 * s * open], [wide * 1.27, outerY - 0.2 * s * open - 0.04 * s], 0.036 * s, 0.25, 0.3);
  // The fold above it, and the lower lid, which is only a hint towards the ear.
  pen.fillStyle = blend(style.skin, "#7a2c34", 0.5, 0.85);
  brush(pen, [-wide * 0.66, top - 0.075 * s], [wide * 0.1, top * 1.16 - 0.085 * s], [wide * 0.98, outerY - 0.27 * s * open], 0.016 * s, 0.6);
  pen.fillStyle = blend(lash, style.skin, 0.12);
  brush(pen, [-wide * 0.16, low * 1.05], [wide * 0.62, low * 1.08], [wide * 1.0, outerY + 0.075 * s], 0.024 * s, 0.75, 0.1);
  if (pose.tears > 0.35) {
    // One tear on its way down the cheek.
    const fall = (pose.tears - 0.35) / 0.65;
    pen.fillStyle = "rgba(190,226,255,0.8)";
    pen.beginPath();
    pen.moveTo(wide * 0.34, low * 1.02);
    pen.bezierCurveTo(wide * 0.5, low + 0.1 * s * fall, wide * 0.72, low + 0.17 * s * fall, wide * 0.52, low + 0.24 * s * fall);
    pen.bezierCurveTo(wide * 0.36, low + 0.28 * s * fall, wide * 0.12, low + 0.2 * s * fall, wide * 0.2, low * 1.02);
    pen.fill();
    pen.fillStyle = "#ffffff";
    pen.beginPath(); pen.ellipse(wide * 0.38, low + 0.19 * s * fall, 0.014 * s, 0.026 * s, 0.2, 0, 7); pen.fill();
  }
  pen.restore();
}

function star(pen: Pen, x: number, y: number, r: number) {
  pen.beginPath();
  for (let n = 0; n < 8; n += 1) { const reach = n % 2 ? r * 0.3 : r; pen.lineTo(x + Math.cos((n * Math.PI) / 4) * reach, y + Math.sin((n * Math.PI) / 4) * reach); }
  pen.closePath();
  pen.fill();
}

/** A bead eye, for a small creature: one dark oval with its light, that still blinks, looks and wells up. */
function bead(pen: Pen, style: FaceStyle, pose: Pose, state: FaceState, side: -1 | 1) {
  const s = style.size;
  const open = pose.open * (1 - state.blink);
  pen.save();
  pen.translate(side * style.gap, 0);
  pen.fillStyle = style.lines;
  if (pose.arch > 0.5 || open < 0.16) {
    const up = pose.arch > 0.5;
    brush(pen, [-0.14 * s, up ? 0.06 * s : -0.01 * s], [0, up ? -0.17 * s : 0.13 * s], [0.14 * s, up ? 0.06 * s : -0.01 * s], 0.056 * s, 0.5, 0.4);
  } else {
    const rx = 0.128 * s * lerp(1, pose.iris, 0.7), ry = 0.19 * s * Math.min(1.12, open) * lerp(1, pose.iris, 0.5);
    pen.translate(state.look[0] * 0.07 * s, -state.look[1] * 0.06 * s);
    pen.save();
    pen.beginPath(); pen.ellipse(0, 0, rx, ry, 0, 0, 7); pen.fill();
    pen.clip();
    const pool = pen.createRadialGradient(0, ry * 0.75, 0, 0, ry * 0.75, rx * 1.35);
    pool.addColorStop(0, style.glint);
    pool.addColorStop(0.55, blend(style.eyes, style.eyes, 0, 0.9));
    pool.addColorStop(1, blend(style.eyes, style.eyes, 0, 0));
    pen.fillStyle = pool;
    pen.fillRect(-rx, -ry, rx * 2, ry * 2);
    if (pose.slope || pose.squint) {
      // A lid of the body's own colour, sloped by the mood.
      pen.fillStyle = style.skin;
      pen.beginPath();
      const inner = -ry + ry * (0.1 - pose.slope) * 0.9, outer = -ry + ry * (0.1 + pose.slope) * 0.9;
      pen.moveTo(-side * rx * 1.2, inner); pen.lineTo(side * rx * 1.2, outer); pen.lineTo(side * rx * 1.2, -ry * 1.4); pen.lineTo(-side * rx * 1.2, -ry * 1.4);
      pen.fill();
    }
    pen.fillStyle = "#ffffff";
    pen.beginPath(); pen.ellipse(-0.045 * s, -ry * 0.42, 0.046 * s * pose.shine, 0.058 * s * pose.shine, -0.3, 0, 7); pen.fill();
    pen.beginPath(); pen.ellipse(0.05 * s, ry * 0.4, 0.02 * s * pose.shine, 0.024 * s * pose.shine, 0, 0, 7); pen.fill();
    if (pose.shine > 1.4) star(pen, 0.045 * s, -ry * 0.1, 0.045 * s);
    if (pose.tears > 0.02) {
      pen.fillStyle = `rgba(214,238,255,${0.9 * pose.tears})`;
      pen.beginPath(); pen.ellipse(0, ry * 0.98, rx * 1.1, ry * 0.32, 0, 0, 7); pen.fill();
    }
    pen.restore();
  }
  if (pose.tears > 0.35) {
    const fall = (pose.tears - 0.35) / 0.65, y = 0.2 * s;
    pen.fillStyle = "rgba(176,220,255,0.9)";
    pen.beginPath(); pen.moveTo(side * 0.06 * s, y - 0.03 * s); pen.quadraticCurveTo(side * 0.17 * s, y + 0.12 * s * fall, side * 0.08 * s, y + 0.2 * s * fall); pen.quadraticCurveTo(-side * 0.01 * s, y + 0.13 * s * fall, side * 0.06 * s, y - 0.03 * s); pen.fill();
  }
  // Brows short enough for a small face.
  if (Math.abs(pose.frown) > 0.15) {
    pen.fillStyle = style.brows;
    const y = -0.3 * s - pose.brow * 0.2;
    brush(pen, [-side * 0.09 * s, y - pose.frown * 0.06], [0, y - 0.02], [side * 0.11 * s, y + pose.frown * 0.05], 0.036 * s * style.brow, 0.4, 0.3);
  }
  pen.restore();
}

function mouth(pen: Pen, style: FaceStyle, pose: Pose, state: FaceState, y: number) {
  const said = state.mouth ? SPOKEN[state.mouth] : null;
  const scale = style.shape === "bead" ? 0.86 : 1;
  const wide = (said ? lerp(said[0], pose.wide, 0.25) : pose.wide) * 0.5 * scale;
  const gape = (said ? said[1] : pose.gape) * 0.5 * scale;
  const curve = pose.curve * wide * 0.55;
  const line = blend(style.lines, "#7a1f2c", 0.45);
  const stir = pose.wobble * wide * 0.16;
  if (gape < 0.035) {
    pen.fillStyle = line;
    if (pose.wobble > 0.4) {
      brush(pen, [-wide, y - curve * 0.5], [-wide * 0.4, y - curve * 0.6 - stir * 2], [0, y], 0.024, 0.5, 0.4);
      brush(pen, [0, y], [wide * 0.4, y + stir], [wide, y - curve * 0.5], 0.024, 0.5, 0.4);
    } else brush(pen, [-wide, y - curve * 0.62], [0, y + curve], [wide, y - curve * 0.62], 0.026, 0.5, 0.3);
    // A little shade under the lip.
    pen.fillStyle = blend(style.skin, "#8a3a3a", 0.35, 0.7);
    brush(pen, [-wide * 0.3, y + 0.07], [0, y + 0.082], [wide * 0.3, y + 0.07], 0.014);
    return;
  }
  const lift = Math.max(-0.05, curve * 0.62), drop = Math.max(0, -curve) * 0.3;
  const outline = () => {
    pen.beginPath();
    pen.moveTo(-wide, y - lift + drop);
    if (pose.wobble > 0.4) { pen.bezierCurveTo(-wide * 0.5, y - drop - stir, -wide * 0.2, y - drop + stir, 0, y - drop * 1.1); pen.bezierCurveTo(wide * 0.2, y - drop - stir, wide * 0.5, y - drop + stir, wide, y - lift + drop); } else pen.bezierCurveTo(-wide * 0.45, y + lift * 0.25 - drop * 1.3, wide * 0.45, y + lift * 0.25 - drop * 1.3, wide, y - lift + drop);
    pen.bezierCurveTo(wide * 0.94, y + gape * 0.75, wide * 0.42, y + gape, 0, y + gape);
    pen.bezierCurveTo(-wide * 0.42, y + gape, -wide * 0.94, y + gape * 0.75, -wide, y - lift + drop);
    pen.closePath();
  };
  pen.save();
  outline();
  pen.fillStyle = "#6e1f30";
  pen.fill();
  pen.clip();
  pen.fillStyle = "#ef7f86";
  pen.beginPath(); pen.ellipse(0, y + gape * 1.08, wide * 0.72, gape * 0.55, 0, 0, 7); pen.fill();
  if (wide > 0.12 && (pose.curve > 0.3 || said)) {
    pen.fillStyle = "#ffffff";
    pen.beginPath(); pen.moveTo(-wide, y - 0.2); pen.lineTo(-wide, y - lift * 0.4); pen.quadraticCurveTo(0, y + Math.min(gape * 0.34, 0.07) + lift * 0.3, wide, y - lift * 0.4); pen.lineTo(wide, y - 0.2); pen.fill();
  }
  pen.restore();
  outline();
  pen.strokeStyle = line;
  pen.lineWidth = 0.02;
  pen.stroke();
}

/** The moods a card offers to look at, in the order the checks know them. */
export const MOOD_NAMES = FACE_MOODS;
