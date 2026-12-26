// The two pictures a painted 3D part is wrapped in: its colour and its fine relief, worked out
// place by place. That is a second or so of arithmetic for each look, so it is written as steps:
// whoever draws a model can let the window breathe between them (model-surfaces.ts).

const channels = (colour) => [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));

/** Smooth noise that repeats without a seam: a number from 0 to 1 for a place on a grid `period` cells wide. */
function tiledNoise(seed) {
  const lattice = (x, y) => {
    let h = (x * 374761393 + y * 668265263 + seed * 1442695041) | 0;
    h = Math.imul(h ^ (h >>> 13), 1274126177);
    return ((h ^ (h >>> 16)) >>> 0) / 0xffffffff;
  };
  const grids = new Map();
  const grid = (period) => {
    let known = grids.get(period);
    if (!known) {
      known = new Float64Array(period * period);
      for (let y = 0; y < period; y += 1) for (let x = 0; x < period; x += 1) known[y * period + x] = lattice(x, y);
      grids.set(period, known);
    }
    return known;
  };
  const ease = (t) => t * t * (3 - 2 * t);
  const one = (x, y, period) => {
    const at = grid(period), x0 = Math.floor(x), y0 = Math.floor(y), fx = ease(x - x0), fy = ease(y - y0);
    const left = x0 % period, right = (x0 + 1) % period, top = (y0 % period) * period, under = ((y0 + 1) % period) * period;
    return (at[top + left] * (1 - fx) + at[top + right] * fx) * (1 - fy) + (at[under + left] * (1 - fx) + at[under + right] * fx) * fy;
  };
  /** Several sizes of it laid over one another; `u` and `v` run from 0 to 1. */
  return (u, v, period, layers = 4) => {
    let sum = 0, weight = 0;
    for (let layer = 0, size = period, gain = 1; layer < layers; layer += 1, size *= 2, gain *= 0.5) { sum += one(u * size, v * size, size) * gain; weight += gain; }
    return sum / weight;
  };
}

/**
 * Scales: the surface is split into `period` × `period` cells that repeat without a seam. For a
 * place, how far it is from the nearest crease between two cells (0 in the crease, about 1 at a
 * scale's middle), and a number that belongs to its cell.
 */
function tiledCells(seed, period) {
  const table = (which) => {
    const made = new Float64Array(period * period);
    for (let y = 0; y < period; y += 1) for (let x = 0; x < period; x += 1) {
      let h = (x * 73856093 + y * 19349663 + (seed + which) * 83492791) | 0;
      h = Math.imul(h ^ (h >>> 15), 2246822519);
      made[y * period + x] = ((h ^ (h >>> 13)) >>> 0) / 0xffffffff;
    }
    return made;
  };
  const across = table(1), down = table(2), ids = table(3);
  return (u, v) => {
    const x = u * period, y = v * period, x0 = Math.floor(x), y0 = Math.floor(y);
    let first = 9, second = 9, id = 0;
    for (let dy = -1; dy <= 1; dy += 1) for (let dx = -1; dx <= 1; dx += 1) {
      const cell = ((y0 + dy + period) % period) * period + ((x0 + dx + period) % period);
      const far = Math.hypot(x0 + dx + 0.15 + 0.7 * across[cell] - x, y0 + dy + 0.15 + 0.7 * down[cell] - y);
      if (far < first) { second = first; first = far; id = ids[cell]; } else if (far < second) second = far;
    }
    return { edge: Math.min(1, (second - first) * 1.6), id };
  };
}

const part01 = (t) => Math.max(0, Math.min(1, t));
const smooth = (low, high, x) => { const t = part01((x - low) / (high - low)); return t * t * (3 - 2 * t); };
const blend = (a, b, t) => { const k = part01(t); return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]; };

/**
 * A living surface, one row at a time: the colour varies in soft blotches, and a second picture
 * gives it fine relief. "hide" is an animal's skin, darker along the back and paler underneath on
 * a loft; "noise" is the grain of sand, rock or bark. Returns both pictures as RGBA bytes.
 */
export function* growSurface({ pattern, shape, color2 }, base, seed, size = 512) {
  const noise = tiledNoise(seed + 7);
  const main = channels(base), dark = channels(color2 || "#1c2218");
  const pale = main.map((c) => Math.round(c + (236 - c) * 0.62));
  // "hide" and "scales" are both scaled skin; only a hide is darker along the back and pale beneath.
  const skin = pattern === "hide" || pattern === "scales", banded = pattern === "hide", loft = shape === "loft";
  const scales = skin ? tiledCells(seed + 3, 34) : null, larges = skin ? tiledCells(seed + 3, 7) : null, smalls = skin ? tiledCells(seed + 3, 22) : null;
  const colour = new Uint8ClampedArray(size * size * 4), relief = new Uint8ClampedArray(size * size * 4);

  const tint = (u, v) => {
    const blotch = noise(u, v, 4), grain = noise(u, v, 32, 2);
    let out = main;
    if (skin && !banded) {
      out = blend(main, dark, smooth(0.42, 0.72, blotch) * 0.6);
    } else if (skin) {
      // Around a loft, a quarter of the way is its back and three quarters is its underside.
      const back = loft ? Math.sin(u * Math.PI * 2) : (v - 0.5) * 2;
      out = back > 0 ? blend(main, dark, smooth(0.1, 0.95, back) * 0.8) : blend(main, pale, smooth(0.25, 0.95, -back) * 0.85);
      out = blend(out, dark, smooth(0.52, 0.7, blotch) * (back > -0.3 ? 0.55 : 0.12));
    } else {
      out = blend(main, dark, smooth(0.35, 0.75, blotch) * 0.55);
    }
    // Each scale is a little lighter or darker than its neighbour, and the creases between are dark.
    const scale = scales?.(u, v);
    const shade = (0.9 + grain * 0.2) * (scale ? (0.86 + scale.id * 0.22) * (0.62 + 0.38 * smooth(0, 0.22, scale.edge)) : 1);
    return [out[0] * shade, out[1] * shade, out[2] * shade];
  };
  const height = (u, v) => {
    // Skin is pebbled: rounded bumps with creases between. Grain is plain fine noise.
    if (!skin) return 60 + 190 * noise(u, v, 28, 3);
    // Domed scales with creases between, small ones inside the large, and slow folds across them.
    const large = larges(u, v), small = smalls(u, v);
    const fold = Math.abs(Math.sin((v * 5 + noise(u, v, 3) * 1.6) * Math.PI));
    return 40 + 120 * smooth(0, 0.35, large.edge) * (0.75 + 0.25 * large.id) + 55 * smooth(0, 0.4, small.edge) + 30 * fold;
  };

  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const u = x / size, v = y / size, at = (y * size + x) * 4;
      const paint = tint(u, v), bump = Math.round(height(u, v));
      for (let c = 0; c < 3; c += 1) { colour[at + c] = Math.round(paint[c]); relief[at + c] = bump; }
      colour[at + 3] = relief[at + 3] = 255;
    }
    yield;
  }
  return { colour, relief, size };
}
