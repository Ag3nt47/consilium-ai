// Turns a model's checked parts (genui.mjs) into solids, joints, looks and movements. The model
// card draws one model with it; the film card draws a whole cast with it (film-stage.ts).
import type * as Three from "three";
import type { ModelClip, ModelData, ModelPart } from "./genui.mjs";
import { faceKey, faceCanvas, paintFace, type FaceState } from "./anime-face";

export type ThreeModule = typeof Three;

const FALLBACK_COLORS = [0x38d7e8, 0x7ee081, 0xf2b84b, 0xb69cff, 0xf27ea9, 0x5fb0ff, 0xc9d36b, 0xf28b6b];
/** Sides of a round solid at each level of detail: [sphere across, sphere down, around a cylinder, capsule cap, torus tube, torus ring, lathe]. */
const SEGMENTS = { low: [10, 6, 8, 2, 6, 14, 10], medium: [20, 12, 20, 5, 12, 32, 24], high: [32, 20, 40, 8, 20, 64, 48] } as const;
export const degrees = (value: number) => (value * Math.PI) / 180;

/** Smooth noise that repeats without a seam: a number from 0 to 1 for a place on a grid `period` cells wide. */
function tiledNoise(seed: number) {
  const lattice = (x: number, y: number) => {
    let h = (x * 374761393 + y * 668265263 + seed * 1442695041) | 0;
    h = Math.imul(h ^ (h >>> 13), 1274126177);
    return ((h ^ (h >>> 16)) >>> 0) / 0xffffffff;
  };
  const ease = (t: number) => t * t * (3 - 2 * t);
  const one = (x: number, y: number, period: number) => {
    const x0 = Math.floor(x), y0 = Math.floor(y), fx = ease(x - x0), fy = ease(y - y0);
    const at = (dx: number, dy: number) => lattice(((x0 + dx) % period + period) % period, ((y0 + dy) % period + period) % period);
    return (at(0, 0) * (1 - fx) + at(1, 0) * fx) * (1 - fy) + (at(0, 1) * (1 - fx) + at(1, 1) * fx) * fy;
  };
  /** Several sizes of it laid over one another; `u` and `v` run from 0 to 1. */
  return (u: number, v: number, period: number, layers = 4) => {
    let sum = 0, weight = 0;
    for (let layer = 0, size = period, gain = 1; layer < layers; layer += 1, size *= 2, gain *= 0.5) { sum += one(u * size, v * size, size) * gain; weight += gain; }
    return sum / weight;
  };
}

/**
 * Scales: the surface is split into cells that repeat without a seam. For a place, how far it is
 * from the nearest crease between two cells (0 in the crease, about 1 at a scale's middle), and
 * a number that belongs to its cell.
 */
function tiledCells(seed: number) {
  const point = (x: number, y: number, period: number, which: number) => {
    const cx = ((x % period) + period) % period, cy = ((y % period) + period) % period;
    let h = (cx * 73856093 + cy * 19349663 + (seed + which) * 83492791) | 0;
    h = Math.imul(h ^ (h >>> 15), 2246822519);
    return ((h ^ (h >>> 13)) >>> 0) / 0xffffffff;
  };
  return (u: number, v: number, period: number) => {
    const x = u * period, y = v * period, x0 = Math.floor(x), y0 = Math.floor(y);
    let first = 9, second = 9, id = 0;
    for (let dy = -1; dy <= 1; dy += 1) for (let dx = -1; dx <= 1; dx += 1) {
      const px = x0 + dx + 0.15 + 0.7 * point(x0 + dx, y0 + dy, period, 1), py = y0 + dy + 0.15 + 0.7 * point(x0 + dx, y0 + dy, period, 2);
      const far = Math.hypot(px - x, py - y);
      if (far < first) { second = first; first = far; id = point(x0 + dx, y0 + dy, period, 3); } else if (far < second) second = far;
    }
    return { edge: Math.min(1, (second - first) * 1.6), id };
  };
}

const channels = (colour: string) => [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));

/**
 * A living surface: the colour varies in soft blotches, and a second picture gives it fine
 * relief. "hide" is an animal's skin, darker along the back and paler underneath on a loft;
 * "noise" is the grain of sand, rock or bark.
 */
function grownSurface(part: ModelPart, base: string, seed: number): { colour: HTMLCanvasElement; relief: HTMLCanvasElement } {
  const size = 512;
  const noise = tiledNoise(seed + 7), cells = tiledCells(seed + 3);
  const main = channels(base), dark = channels(part.color2 || "#1c2218");
  const pale = main.map((c) => Math.round(c + (236 - c) * 0.62));
  const blend = (a: number[], b: number[], t: number) => a.map((c, i) => c + (b[i] - c) * Math.max(0, Math.min(1, t)));
  const smooth = (low: number, high: number, x: number) => { const t = Math.max(0, Math.min(1, (x - low) / (high - low))); return t * t * (3 - 2 * t); };
  const make = (fill: (u: number, v: number) => number[]) => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = size;
    const paint = canvas.getContext("2d");
    if (!paint) return canvas;
    const image = paint.createImageData(size, size);
    for (let y = 0; y < size; y += 1) for (let x = 0; x < size; x += 1) image.data.set([...fill(x / size, y / size).map(Math.round), 255], (y * size + x) * 4);
    paint.putImageData(image, 0, 0);
    return canvas;
  };
  // "hide" and "scales" are both scaled skin; only a hide is darker along the back and pale beneath.
  const skin = part.pattern === "hide" || part.pattern === "scales";
  const banded = part.pattern === "hide";
  const loft = part.shape === "loft";
  const colour = make((u, v) => {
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
    const scale = skin ? cells(u, v, 34) : null;
    const shade = (0.9 + grain * 0.2) * (scale ? (0.86 + scale.id * 0.22) * (0.62 + 0.38 * smooth(0, 0.22, scale.edge)) : 1);
    return out.map((c) => Math.min(255, c * shade));
  });
  const relief = make((u, v) => {
    // Skin is pebbled: rounded bumps with creases between. Grain is plain fine noise.
    if (!skin) { const height = 60 + 190 * noise(u, v, 28, 3); return [height, height, height]; }
    // Domed scales with creases between, small ones inside the large, and slow folds across them.
    const large = cells(u, v, 7), small = cells(u, v, 22);
    const fold = Math.abs(Math.sin((v * 5 + noise(u, v, 3) * 1.6) * Math.PI));
    const height = 40 + 120 * smooth(0, 0.35, large.edge) * (0.75 + 0.25 * large.id) + 55 * smooth(0, 0.4, small.edge) + 30 * fold;
    return [height, height, height];
  });
  return { colour, relief };
}

/** A ripple picture for the sea's surface: soft light and dark bands that repeat without a seam. */
export function rippleCanvas(): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 128;
  const paint = canvas.getContext("2d");
  if (!paint) return canvas;
  const image = paint.createImageData(128, 128);
  for (let y = 0; y < 128; y += 1) {
    for (let x = 0; x < 128; x += 1) {
      const u = (x / 128) * Math.PI * 2, v = (y / 128) * Math.PI * 2;
      const height = Math.sin(u * 3 + Math.sin(v * 2) * 1.3) + Math.sin(v * 5 + Math.cos(u * 2) * 1.1) * 0.6 + Math.sin((u + v) * 7) * 0.3;
      const shade = Math.round(128 + height * 50);
      image.data.set([shade, shade, shade, 255], (y * 128 + x) * 4);
    }
  }
  paint.putImageData(image, 0, 0);
  return canvas;
}

/**
 * The skin of a loft: rings around a smooth path, each an oval of the path's two radii there,
 * closed with a rounded cap at each end. Returns plain numbers for a mesh.
 */
function loftArrays(path: [number, number, number, number, number][], around: number, along: number, first?: number[], level = false) {
  // Catmull-Rom through the points, for the place and for the two radii alike.
  const at = (i: number) => path[Math.max(0, Math.min(path.length - 1, i))];
  const spline = (a: number, b: number, c: number, d: number, t: number) =>
    0.5 * ((2 * b) + (-a + c) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (-a + 3 * b - 3 * c + d) * t * t * t);
  const rings: number[][] = [];
  for (let i = 0; i < path.length - 1; i += 1) {
    for (let step = 0; step < along; step += 1) {
      const t = step / along;
      rings.push([0, 1, 2, 3, 4].map((k) => spline(at(i - 1)[k], at(i)[k], at(i + 1)[k], at(i + 2)[k], t)));
    }
  }
  rings.push(path[path.length - 1].slice());
  const least = Math.min(...path.map((point) => Math.min(point[3], point[4]))) * 0.5;
  for (const ring of rings) { ring[3] = Math.max(ring[3], least); ring[4] = Math.max(ring[4], least); }

  const positions: number[] = [], normals: number[] = [], uvs: number[] = [], indices: number[] = [];
  const sub = (a: number[], b: number[]) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
  const cross = (a: number[], b: number[]) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const unit = (a: number[]) => { const length = Math.hypot(a[0], a[1], a[2]) || 1; return [a[0] / length, a[1] / length, a[2] / length]; };
  let side = first ?? [1, 0, 0];
  // The surface picture is laid in squares: once around is one unit, and along is measured in girths.
  let girth = 0;
  for (const ring of rings) girth += (Math.PI * (ring[3] + ring[4])) / rings.length;
  const along_v: number[] = [0];
  for (let i = 1; i < rings.length; i += 1) along_v.push(along_v[i - 1] + Math.hypot(rings[i][0] - rings[i - 1][0], rings[i][1] - rings[i - 1][1], rings[i][2] - rings[i - 1][2]) / girth);
  const frames = rings.map((ring, i) => {
    const tangent = level ? [0, path[path.length - 1][1] < path[0][1] ? -1 : 1, 0] : unit(sub(rings[Math.min(rings.length - 1, i + 1)], rings[Math.max(0, i - 1)]));
    // "Wide" is sideways and "tall" is up wherever the path is not itself going straight up.
    const sideways = cross([0, 1, 0], tangent);
    if (!first && Math.hypot(sideways[0], sideways[1], sideways[2]) > 0.15) side = unit(sideways);
    else side = unit(sub(side, tangent.map((n) => n * (side[0] * tangent[0] + side[1] * tangent[1] + side[2] * tangent[2]))));
    return { centre: ring.slice(0, 3), tangent, side: side.slice(), up: unit(cross(tangent, side)), wide: ring[3], tall: ring[4] };
  });
  const addRing = (centre: number[], frame: typeof frames[number], shrink: number, lean: number, outward: number[], v: number) => {
    for (let k = 0; k <= around; k += 1) {
      const angle = (k / around) * Math.PI * 2, cos = Math.cos(angle), sin = Math.sin(angle);
      positions.push(...[0, 1, 2].map((n) => centre[n] + (frame.side[n] * frame.wide * cos + frame.up[n] * frame.tall * sin) * shrink));
      const flat = unit([0, 1, 2].map((n) => (frame.side[n] * cos) / frame.wide + (frame.up[n] * sin) / frame.tall));
      normals.push(...unit([0, 1, 2].map((n) => flat[n] * Math.cos(lean) + outward[n] * Math.sin(lean))));
      uvs.push(k / around, v);
    }
  };
  const cap = (frame: typeof frames[number], direction: 1 | -1, v: number, first: boolean) => {
    const outward = frame.tangent.map((n) => n * direction);
    const reach = Math.min(frame.wide, frame.tall) * (level ? 0.03 : 1);
    const steps = level ? [Math.PI / 6, Math.PI / 3, Math.PI * 0.4999] : [Math.PI / 6, Math.PI / 3, Math.PI * 0.46];
    for (const lean of first ? steps.slice().reverse() : steps) {
      addRing([0, 1, 2].map((n) => frame.centre[n] + outward[n] * reach * Math.sin(lean)), frame, Math.cos(lean), lean, outward, v);
    }
  };
  cap(frames[0], -1, 0, true);
  frames.forEach((frame, i) => addRing(frame.centre, frame, 1, 0, frame.tangent, along_v[i]));
  cap(frames[frames.length - 1], 1, along_v[along_v.length - 1], false);
  const count = positions.length / 3 / (around + 1);
  for (let ring = 0; ring < count - 1; ring += 1) {
    for (let k = 0; k < around; k += 1) {
      const a = ring * (around + 1) + k, b = a + around + 1;
      indices.push(a, a + 1, b, b, a + 1, b + 1);
    }
  }
  if (level) {
    // Slices of different sizes slope between one another: the light follows the slope, not only the section.
    const wide = around + 1;
    const corner = (ring: number, k: number) => { const n = (Math.max(0, Math.min(count - 1, ring)) * wide + ((k % around) + around) % around) * 3; return positions.slice(n, n + 3); };
    for (let ring = 0; ring < count; ring += 1) for (let k = 0; k < wide; k += 1) {
      const slope = cross(sub(corner(ring + 1, k), corner(ring - 1, k)), sub(corner(ring, k + 1), corner(ring, k - 1)));
      const n = (ring * wide + k) * 3;
      if (Math.hypot(slope[0], slope[1], slope[2]) < 1e-12) continue;
      const flat = unit(slope), out = flat[0] * normals[n] + flat[1] * normals[n + 1] + flat[2] * normals[n + 2] < 0 ? -1 : 1;
      for (const c of [0, 1, 2]) normals[n + c] = flat[c] * out;
    }
  }
  return { positions, normals, uvs, indices };
}

/** A small picture for a part's surface, drawn from two colours and a pattern's name. */
function patternCanvas(part: ModelPart, base: string, seed: number): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 128;
  const paint = canvas.getContext("2d");
  if (!paint) return canvas;
  const second = part.color2 || "#101418";
  paint.fillStyle = base;
  paint.fillRect(0, 0, 128, 128);
  paint.fillStyle = second;
  paint.strokeStyle = second;
  let state = (seed + 1) * 2654435761;
  const random = () => { state = (state ^ (state << 13)) >>> 0; state ^= state >>> 17; state = (state ^ (state << 5)) >>> 0; return state / 0xffffffff; };
  if (part.pattern === "stripes") {
    for (let y = 0; y < 128; y += 32) {
      paint.beginPath();
      paint.moveTo(0, y + 6);
      for (let x = 0; x <= 128; x += 16) paint.lineTo(x, y + 6 + (x % 32 ? 7 : 0));
      for (let x = 128; x >= 0; x -= 16) paint.lineTo(x, y + 18 + (x % 32 ? 5 : 0));
      paint.fill();
    }
  } else if (part.pattern === "spots") {
    for (let i = 0; i < 22; i += 1) {
      const x = random() * 128, y = random() * 128, r = 4 + random() * 9;
      // Drawn again across each edge, so the picture repeats without a seam.
      for (const dx of [-128, 0, 128]) for (const dy of [-128, 0, 128]) { paint.beginPath(); paint.ellipse(x + dx, y + dy, r, r * 0.8, random() * 3, 0, Math.PI * 2); paint.fill(); }
    }
  } else if (part.pattern === "scales") {
    paint.lineWidth = 2.5;
    for (let row = 0; row <= 8; row += 1) {
      for (let column = -1; column <= 8; column += 1) {
        paint.beginPath();
        paint.arc(column * 16 + (row % 2 ? 8 : 0) + 8, row * 16, 8, 0, Math.PI);
        paint.stroke();
      }
    }
  } else if (part.pattern === "checker") {
    for (let row = 0; row < 4; row += 1) for (let column = 0; column < 4; column += 1) if ((row + column) % 2) paint.fillRect(column * 32, row * 32, 32, 32);
  }
  return canvas;
}

/**
 * Surfaces already grown, by their look and their place among a model's looks. Growing one is a
 * second or so of work, and a scene is built again whenever its card scrolls back into view or
 * a newer version takes its place: the pictures are the same each time, so they are kept.
 */
const GROWN = new Map<string, { colour: HTMLCanvasElement; relief: HTMLCanvasElement }>();
function keptSurface(key: string, grow: () => { colour: HTMLCanvasElement; relief: HTMLCanvasElement }) {
  const kept = GROWN.get(key);
  if (kept) {
    // Asked for again: it becomes the newest, so the ones dropped are the ones longest unused.
    GROWN.delete(key);
    GROWN.set(key, kept);
    return kept;
  }
  const made = grow();
  GROWN.set(key, made);
  if (GROWN.size > 24) GROWN.delete(GROWN.keys().next().value as string);
  return made;
}

/** What the anime look shares across every part of a scene: how thick the line is, the light's tint on what is not shaded, and the sketch. */
export interface Ink {
  /** The line's width as a share of the picture's height, already multiplied by the camera's spread. */
  width: { value: number };
  /** Lines nearer than this to a surface behind them are left out, so joints that meet show no seam. */
  push: { value: number };
  tint: { value: Three.Color };
  rim: { value: Three.Color };
  sketch: { value: number };
}
export const makeInk = (THREE: ThreeModule): Ink => ({
  width: { value: 0.002 }, push: { value: 0 }, tint: { value: new THREE.Color(1, 1, 1) }, rim: { value: new THREE.Color(0, 0, 0) }, sketch: { value: 0 },
});

type Skinned = { material: Three.MeshStandardMaterial; map: Three.Texture | null; relief: Three.Texture | null; tiles: number };
export interface BuiltModel {
  group: Three.Group;
  joints: Map<string, Three.Group>;
  materials: Three.MeshStandardMaterial[];
  toons: Three.MeshToonMaterial[];
  /** The patterned parts a person's own picture can be wrapped over. */
  skinned: Skinned[];
  triangles: number;
  /** The drawn look (`true`) or the plain one, with its lines. */
  draw(on: boolean): void;
  /** Lines around the scenery too, for a sketch. */
  outlineScenery(on: boolean): void;
  /** The width of the cartoon look's line, in the model's own units. */
  line(width: number): void;
  /** How brightly what glows shines, from 0 (out) to 1. */
  shine(level: number): void;
  /** Whether the model has a face to show an expression on. */
  hasFace: boolean;
  face(state: FaceState): void;
}

/** The anime look: one hard step from light to shade, a rim of light, and one clean highlight on what is glossy. */
function animeShader(material: Three.MeshToonMaterial, ink: Ink, part: ModelPart, shine: { value: number }, reach: number) {
  const halo = part.glow && part.opacity < 1;
  material.onBeforeCompile = (shader) => {
    Object.assign(shader.uniforms, { inkShine: part.glow ? shine : { value: 0 }, inkRim: ink.rim, inkSketch: ink.sketch, inkSoft: { value: part.scenery ? 0.35 : 0 }, inkGloss: { value: part.scenery ? 0 : part.roughness < 0.35 ? 0.35 : 0 }, inkBeam: { value: part.shape === "loft" ? 1 / reach : 0 }, inkEdge: { value: part.scenery ? 0 : 1 }, inkTurn: { value: part.face ? -0.16 : 0.1 } });
    // How far along a beam: its light is spent by the end of it.
    if (halo) shader.vertexShader = `varying float inkAlong;\nuniform float inkBeam;\n${shader.vertexShader}`.replace("#include <begin_vertex>", "#include <begin_vertex>\n inkAlong = uv.y * inkBeam;");
    shader.fragmentShader = `${halo ? "varying float inkAlong;\n" : ""}uniform float inkShine;\nuniform vec3 inkRim;\nuniform float inkSketch;\nuniform float inkSoft;\nuniform float inkGloss;\nuniform float inkEdge;\nuniform float inkTurn;\n${shader.fragmentShader}`
      .replace("#include <gradientmap_pars_fragment>", `vec3 getGradientIrradiance( vec3 normal, vec3 lightDirection ) {
        float facing = dot( normal, lightDirection );
        float edge = fwidth( facing ) * 0.8 + inkSoft + 0.004;
        return vec3( smoothstep( inkTurn - edge, inkTurn + edge, facing ) );
      }`)
      .replace("#include <color_fragment>", `#include <color_fragment>
        diffuseColor.rgb = mix( diffuseColor.rgb, vec3( 0.80 + 0.2 * smoothstep( 0.02, 0.5, dot( diffuseColor.rgb, vec3( 0.3, 0.6, 0.1 ) ) ) ), inkSketch );`)
      .replace("#include <opaque_fragment>", `
        #if NUM_DIR_LIGHTS > 0
          vec3 inkView = normalize( vViewPosition );
          vec3 inkLight = directionalLights[ 0 ].direction;
          float inkAway = 1.0 - clamp( dot( normal, inkView ), 0.0, 1.0 );
          float inkSoftness = fwidth( inkAway ) + 0.01;
          outgoingLight += inkEdge * ( 1.0 - inkSketch ) * inkRim * smoothstep( 0.66 - inkSoftness, 0.66 + inkSoftness, inkAway ) * smoothstep( -0.1, 0.25, dot( normal, inkLight ) );
          float inkGlint = dot( normal, normalize( inkLight + inkView + vec3( 0.0, 0.35, 0.0 ) ) );
          float inkCrisp = fwidth( inkGlint ) + 0.002;
          outgoingLight += inkGloss * ( 1.0 - inkSketch ) * directionalLights[ 0 ].color * 0.32 * smoothstep( 0.0, 0.2, dot( normal, inkLight ) ) * smoothstep( 0.02, 0.3, dot( reflectedLight.directDiffuse, vec3( 1.0 ) ) ) * smoothstep( 0.955 - inkCrisp, 0.955 + inkCrisp, inkGlint );
        #endif
        // What shines is its own colour, a little deeper where it turns away; a halo or a beam has no edge.
        vec3 inkOwn = diffuseColor.rgb * max( 1.0, inkShine );
        ${halo ? "" : "#if NUM_DIR_LIGHTS > 0\n inkOwn *= mix( vec3( 1.0, 0.8, 0.56 ), vec3( 1.0 ), smoothstep( 0.30, 0.34, dot( normal, normalize( vec3( -0.25, 0.75, 0.75 ) ) ) ) );\n #endif"}
        outgoingLight = mix( outgoingLight, inkOwn, min( 1.0, inkShine ) * ( 1.0 - inkSketch ) );
        ${halo ? "diffuseColor.a *= inkShine * ( 1.0 - 0.7 * inkSketch ) * pow( 1.0 - clamp( inkAway, 0.0, 1.0 ), 2.6 ) * ( 1.0 - clamp( inkAlong, 0.0, 1.0 ) );" : ""}
        #include <opaque_fragment>`);
  };
}

/** The line around a solid: the solid again, a little fatter and seen from inside. In the anime look its width follows the picture, not the model. */
function lineMaterial(THREE: ThreeModule, colour: Three.Color, look: "cartoon" | "anime", width: { value: number }, ink: Ink) {
  const made = new THREE.MeshBasicMaterial({ color: look === "anime" ? colour.clone().multiplyScalar(0.16).lerp(new THREE.Color(0x120a1c), 0.45) : 0x10141a, side: THREE.BackSide, fog: look !== "anime" });
  made.onBeforeCompile = (shader) => {
    if (look === "cartoon") {
      shader.uniforms.inkWidth = width;
      shader.vertexShader = `uniform float inkWidth;\n${shader.vertexShader}`.replace("#include <begin_vertex>", "vec3 transformed = position + normalize(normal) * inkWidth;");
      return;
    }
    Object.assign(shader.uniforms, { inkWidth: ink.width, inkPush: ink.push, inkTint: ink.tint, inkSketch: ink.sketch });
    shader.vertexShader = `uniform float inkWidth;\nuniform float inkPush;\n${shader.vertexShader}`.replace("#include <project_vertex>", `
      vec4 mvPosition = modelViewMatrix * vec4( transformed, 1.0 );
      vec3 inkNormal = normalize( normalMatrix * normal );
      mvPosition.xy += normalize( inkNormal.xy + vec2( 1e-5 ) ) * min( 1.0, length( inkNormal.xy ) * 1.6 ) * inkWidth * -mvPosition.z;
      mvPosition.z -= inkPush;
      gl_Position = projectionMatrix * mvPosition;`);
    shader.fragmentShader = `uniform vec3 inkTint;\nuniform float inkSketch;\n${shader.fragmentShader}`
      .replace("#include <color_fragment>", "#include <color_fragment>\n diffuseColor.rgb = mix( diffuseColor.rgb * ( 0.35 + 0.65 * inkTint ), vec3( 0.05, 0.055, 0.09 ), inkSketch );");
  };
  return made;
}

/** The front of a part as a sheet of its own just above it, for the face drawn on it. */
function faceSheet(THREE: ThreeModule, geometry: Three.BufferGeometry) {
  geometry.computeBoundingBox();
  const box = geometry.boundingBox!;
  const place = geometry.attributes.position, normal = geometry.attributes.normal, order = geometry.index!;
  const wide = box.max.x - box.min.x, tall = box.max.y - box.min.y, lift = Math.max(wide, tall) * 0.004;
  const positions: number[] = [], normals: number[] = [], uvs: number[] = [];
  for (let at = 0; at < order.count; at += 3) {
    const corners = [0, 1, 2].map((n) => order.getX(at + n));
    if (corners.some((i) => normal.getZ(i) < 0.02)) continue;
    for (const i of corners) {
      positions.push(place.getX(i) + normal.getX(i) * lift, place.getY(i) + normal.getY(i) * lift, place.getZ(i) + normal.getZ(i) * lift);
      normals.push(normal.getX(i), normal.getY(i), normal.getZ(i));
      uvs.push((place.getX(i) - box.min.x) / wide, (place.getY(i) - box.min.y) / tall);
    }
  }
  const sheet = new THREE.BufferGeometry();
  sheet.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
  sheet.setAttribute("normal", new THREE.Float32BufferAttribute(normals, 3));
  sheet.setAttribute("uv", new THREE.Float32BufferAttribute(uvs, 2));
  return { sheet, ratio: tall / wide };
}

/** One part's solid. */
function solidOf(THREE: ThreeModule, part: ModelPart, detail: ModelData["detail"]): Three.BufferGeometry {
  const [across, down, around, cap, tube, ring, lathe] = SEGMENTS[detail];
  if (part.shape === "box") return new THREE.BoxGeometry(...part.size);
  if (part.shape === "sphere") return new THREE.SphereGeometry(part.radius, across, down);
  if (part.shape === "cylinder") return new THREE.CylinderGeometry(part.radiusTop, part.radius, part.height, around);
  if (part.shape === "cone") return new THREE.ConeGeometry(part.radius, part.height, around);
  if (part.shape === "capsule") return new THREE.CapsuleGeometry(part.radius, part.height, cap, Math.max(6, Math.round(around * 0.6)));
  if (part.shape === "torus") return new THREE.TorusGeometry(part.radius, part.tube, tube, ring);
  if (part.shape === "lathe") return new THREE.LatheGeometry(part.profile.map(([radius, y]) => new THREE.Vector2(radius, y)), lathe);
  if (part.shape === "loft") {
    const made = loftArrays(part.path, Math.max(8, Math.round(around * 0.6)), detail === "low" ? 2 : detail === "medium" ? 4 : 7, part.side, part.level);
    const skin = new THREE.BufferGeometry();
    skin.setAttribute("position", new THREE.Float32BufferAttribute(made.positions, 3));
    skin.setAttribute("normal", new THREE.Float32BufferAttribute(made.normals, 3));
    skin.setAttribute("uv", new THREE.Float32BufferAttribute(made.uvs, 2));
    skin.setIndex(made.indices);
    skin.userData.reach = made.uvs[made.uvs.length - 1];
    return skin;
  }
  return new THREE.ExtrudeGeometry(new THREE.Shape(part.outline.map(([x, y]) => new THREE.Vector2(x, y))), { depth: part.depth, bevelEnabled: false });
}

/**
 * The model as joints and solids. Each part is a joint (where it sits and turns) holding its
 * solid; a part with a parent hangs from the parent's joint, so turning a thigh carries the shin
 * and the foot. Whatever it makes that must be given back is added to `cleanups`.
 */
export function buildModel(THREE: ThreeModule, data: ModelData, cleanups: (() => void)[], look: "cartoon" | "anime", ink = makeInk(THREE)): BuiltModel {
  const group = new THREE.Group();
  const joints = new Map<string, Three.Group>();
  const materials: Three.MeshStandardMaterial[] = [];
  const toons: Three.MeshToonMaterial[] = [];
  // A model that is all scenery is a set: it is counted, and saved to a file, as itself.
  const setting = data.parts.every((part) => part.scenery);
  const outlines: { line: Three.Mesh; scenery: boolean }[] = [];
  const skinned: Skinned[] = [];
  const surfaces = new Map<string, { colour: HTMLCanvasElement; relief: HTMLCanvasElement }>();
  const faces: { show(state: FaceState): void; sheet: Three.Mesh }[] = [];
  const bands = new THREE.DataTexture(new Uint8Array([70, 70, 70, 255, 150, 150, 150, 255, 215, 215, 215, 255, 255, 255, 255, 255]), 4, 1);
  bands.minFilter = bands.magFilter = THREE.NearestFilter;
  bands.needsUpdate = true;
  const inkWidth = { value: 0.01 };
  const lines = new Map<string, Three.MeshBasicMaterial>();
  const lineFor = (colour: string) => {
    const key = look === "anime" ? colour : "";
    const known = lines.get(key);
    if (known) return known;
    const made = lineMaterial(THREE, new THREE.Color(colour), look, inkWidth, ink);
    lines.set(key, made);
    return made;
  };
  cleanups.push(() => bands.dispose(), () => { for (const line of lines.values()) line.dispose(); });
  const shine = { value: 1 };
  const lamps: Three.Mesh[] = [];
  let count = 0, drawn = false, sketched = false;
  const showLines = () => { for (const { line, scenery } of outlines) line.visible = drawn && (!scenery || sketched); };
  data.parts.forEach((part, index) => {
    const geometry = solidOf(THREE, part, data.detail);
    if ((part.shape === "lathe" || part.shape === "cone") && (part.pattern === "noise" || part.pattern === "hide")) {
      // Grain is laid flat across a turned shape, seen from above: wrapped around it, it would draw rings.
      const place = geometry.attributes.position;
      let reach = 1e-6;
      for (let i = 0; i < place.count; i += 1) reach = Math.max(reach, Math.abs(place.getX(i)), Math.abs(place.getZ(i)));
      const flat: number[] = [];
      for (let i = 0; i < place.count; i += 1) flat.push(place.getX(i) / (2 * reach) + 0.5, place.getZ(i) / (2 * reach) + 0.5);
      geometry.setAttribute("uv", new THREE.Float32BufferAttribute(flat, 2));
    }
    if (!part.scenery || setting) count += (geometry.index ? geometry.index.count : geometry.attributes.position.count) / 3;
    const base = part.color || `#${FALLBACK_COLORS[index % FALLBACK_COLORS.length].toString(16).padStart(6, "0")}`;
    const material = new THREE.MeshStandardMaterial({ color: base, metalness: part.metalness, roughness: part.roughness, side: THREE.DoubleSide, flatShading: data.shading === "flat" });
    if (part.pattern === "hide" || part.pattern === "noise" || part.pattern === "scales") {
      // Colour is laid once around the part; the relief repeats, so it stays fine.
      const key = `${part.pattern}|${base}|${part.color2}|${part.shape === "loft"}`;
      const grown = surfaces.get(key) ?? keptSurface(`${key}|${surfaces.size}`, () => grownSurface(part, base, surfaces.size));
      surfaces.set(key, grown);
      const colour = new THREE.CanvasTexture(grown.colour), relief = new THREE.CanvasTexture(grown.relief);
      colour.colorSpace = THREE.SRGBColorSpace;
      for (const texture of [colour, relief]) texture.wrapS = texture.wrapT = THREE.RepeatWrapping;
      colour.anisotropy = relief.anisotropy = 8;
      const wide = part.pattern === "noise" ? Math.max(1, part.patternScale / 4) : part.pattern === "scales" ? Math.max(1, Math.round(part.patternScale / 5)) : 1;
      colour.repeat.set(wide, wide);
      relief.repeat.set(part.patternScale, part.patternScale);
      material.map = colour;
      material.bumpMap = relief;
      material.bumpScale = part.pattern === "noise" ? 1.4 : 3.2;
      material.color.set(0xffffff);
      cleanups.push(() => colour.dispose(), () => relief.dispose());
    } else if (part.pattern !== "none") {
      const texture = new THREE.CanvasTexture(patternCanvas(part, base, index));
      texture.colorSpace = THREE.SRGBColorSpace;
      texture.wrapS = texture.wrapT = THREE.RepeatWrapping;
      texture.repeat.set(part.patternScale, part.patternScale);
      material.map = texture;
      // The same picture gives the surface a little relief, so scales catch the light.
      material.bumpMap = texture;
      material.bumpScale = 0.6;
      material.color.set(0xffffff);
      cleanups.push(() => texture.dispose());
    }
    materials.push(material);
    if (!part.scenery && part.pattern !== "none") skinned.push({ material, map: material.map, relief: material.bumpMap, tiles: part.pattern === "hide" ? 2 : Math.max(1, part.patternScale / 2) });
    // The drawn looks. Cartoon: flat bands of light and a dark line around every solid. Anime: light or shade, nothing between.
    const toon = new THREE.MeshToonMaterial({ color: material.color, map: material.map, gradientMap: look === "cartoon" ? bands : null, side: THREE.DoubleSide });
    if (look === "anime") animeShader(toon, ink, part, shine, geometry.userData.reach ?? 1);
    toons.push(toon);
    const seeThrough = part.opacity < 1;
    if (seeThrough) for (const each of [material, toon]) Object.assign(each, { transparent: true, opacity: part.opacity, depthWrite: false });
    // What glows is its own colour whatever the light, and its halo is laid over what is behind it.
    const lamp = part.glow ? new THREE.MeshBasicMaterial({ color: material.color, map: material.map, fog: false, toneMapped: false, side: THREE.DoubleSide, transparent: seeThrough, opacity: part.opacity, depthWrite: !seeThrough, blending: THREE.NormalBlending }) : null;
    if (part.glow && look === "anime") toon.fog = false;
    const looks: Three.Material[] = lamp ? [lamp, look === "anime" ? toon : lamp] : [material, toon];
    const mesh = new THREE.Mesh<Three.BufferGeometry, Three.Material>(geometry, looks[0]);
    // Ground turned on a lathe takes shadows but throws none: lit from low, it would shade itself in rings.
    mesh.receiveShadow = !part.glow && !part.face;
    mesh.castShadow = !(part.scenery && part.shape === "lathe") && !part.glow && !seeThrough;
    if (part.glow && !part.scenery && !seeThrough) lamps.push(mesh);
    material.shadowSide = toon.shadowSide = THREE.BackSide;
    mesh.userData.looks = looks;
    if ((!part.scenery || look === "anime") && !seeThrough && !(part.scenery && part.glow)) {
      const line = new THREE.Mesh(geometry, lineFor(part.color || base));
      line.name = "outline";
      line.visible = false;
      line.userData.skip = true;
      outlines.push({ line, scenery: part.scenery });
      mesh.add(line);
    }
    if (part.face) {
      const { sheet, ratio } = faceSheet(THREE, geometry);
      const canvas = faceCanvas(ratio);
      const picture = new THREE.CanvasTexture(canvas);
      picture.colorSpace = THREE.SRGBColorSpace;
      picture.anisotropy = 8;
      const paint = new THREE.MeshBasicMaterial({ map: picture, transparent: true, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -4, premultipliedAlpha: true });
      // A face is not shaded, or its features would be cut in two: it only takes the light's tint.
      paint.color = ink.tint.value;
      const skin = new THREE.Mesh(sheet, paint);
      skin.name = "face";
      skin.userData.skip = true;
      skin.renderOrder = 1;
      mesh.add(skin);
      let shown = "";
      const style = part.face;
      faces.push({ sheet: skin, show: (state) => {
        const key = faceKey(state);
        if (key === shown) return;
        shown = key;
        paintFace(canvas, style, state);
        picture.needsUpdate = true;
      } });
      cleanups.push(() => sheet.dispose(), () => picture.dispose(), () => paint.dispose());
    }
    mesh.name = `${part.name} solid`;
    mesh.position.set(...part.offset);
    mesh.scale.set(...part.scale);
    const joint = new THREE.Group();
    joint.name = part.name;
    joint.userData.skip = part.scenery && !setting;
    joint.position.set(...part.position);
    joint.rotation.set(degrees(part.rotation[0]), degrees(part.rotation[1]), degrees(part.rotation[2]));
    joint.add(mesh);
    joints.set(part.id, joint);
    cleanups.push(() => geometry.dispose(), () => material.dispose(), () => toon.dispose(), () => lamp?.dispose());
  });
  for (const part of data.parts) (part.parent ? joints.get(part.parent) ?? group : group).add(joints.get(part.id)!);
  return {
    group, joints, materials, toons, skinned, triangles: Math.round(count), hasFace: faces.length > 0,
    draw: (on) => {
      drawn = on;
      group.traverse((object) => { const looks = object.userData.looks; if (looks) (object as Three.Mesh).material = looks[on ? 1 : 0]; });
      showLines();
    },
    outlineScenery: (on) => { sketched = on; showLines(); },
    line: (width) => { inkWidth.value = width; },
    shine: (level) => {
      shine.value = level;
      // A lamp that is out is in the light like anything else, and throws a shadow.
      for (const solid of lamps) solid.castShadow = level < 0.5;
    },
    face: (state) => { for (const face of faces) face.show(state); },
  };
}

/** Between two keys: evenly, or slow away from one and slow into the next. */
const EASED = [0.15, 0.3, 0.45, 0.6, 0.75, 0.9];
const settle = (t: number) => t * t * (3 - 2 * t);

/** One of the model's movements for a mixer: every key is a turn in degrees, a place or a stretch, at a time in seconds. */
export function clipOf(THREE: ThreeModule, clip: ModelClip, joints: Map<string, Three.Group>): Three.AnimationClip {
  const euler = new THREE.Euler();
  const turn = new THREE.Quaternion(), from = new THREE.Quaternion(), to = new THREE.Quaternion();
  const tracks: Three.KeyframeTrack[] = [];
  const quaternion = (key: number[], out: Three.Quaternion) => out.setFromEuler(euler.set(degrees(key[1]), degrees(key[2]), degrees(key[3])));
  for (const track of clip.tracks) {
    const joint = joints.get(track.part);
    if (!joint) continue;
    if (track.rotation) {
      const times: number[] = [], values: number[] = [];
      track.rotation.forEach((key, index) => {
        const before = track.rotation![index - 1];
        if (before && clip.ease) for (const t of EASED) { quaternion(before, from); quaternion(key, to); turn.slerpQuaternions(from, to, settle(t)); times.push(before[0] + (key[0] - before[0]) * t); values.push(turn.x, turn.y, turn.z, turn.w); }
        quaternion(key, turn);
        times.push(key[0]);
        values.push(turn.x, turn.y, turn.z, turn.w);
      });
      tracks.push(new THREE.QuaternionKeyframeTrack(`${joint.uuid}.quaternion`, times, values));
    }
    for (const what of ["position", "scale"] as const) {
      const keys = track[what];
      if (!keys) continue;
      const times: number[] = [], values: number[] = [];
      keys.forEach((key, index) => {
        const before = keys[index - 1];
        if (before && clip.ease) for (const t of EASED) { times.push(before[0] + (key[0] - before[0]) * t); for (const n of [1, 2, 3]) values.push(before[n] + (key[n] - before[n]) * settle(t)); }
        times.push(key[0]);
        values.push(key[1], key[2], key[3]);
      });
      tracks.push(new THREE.VectorKeyframeTrack(`${joint.uuid}.${what}`, times, values));
    }
  }
  return new THREE.AnimationClip(clip.name, clip.duration, tracks);
}

/**
 * Lights for the drawn looks: what the light reaches is exactly its own colour times `lit`, and
 * what it does not reach is exactly the part's colour times `shade`.
 */
export function drawnLight(THREE: ThreeModule, key: Three.DirectionalLight, fill: Three.HemisphereLight, lit: string, shade: string, strength: number, ink: Ink) {
  const bright = new THREE.Color(lit).multiplyScalar(strength), dim = new THREE.Color(shade);
  fill.color.copy(dim);
  fill.groundColor.copy(dim);
  fill.intensity = Math.PI;
  key.color.setRGB(Math.max(0, bright.r - dim.r), Math.max(0, bright.g - dim.g), Math.max(0, bright.b - dim.b));
  key.intensity = Math.PI;
  ink.tint.value.setRGB(...([["r"], ["g"], ["b"]] as ["r" | "g" | "b"][]).map(([c]) => Math.min(1, Math.max(dim[c], dim[c] * 0.25 + Math.max(bright[c], dim[c]) * 0.75))) as [number, number, number]);
  ink.rim.value.copy(bright).multiplyScalar(0.22);
}

/** The colours of a sky, from the horizon to straight up, as a dome to stand inside. */
export function skyDome(THREE: ThreeModule, sky: [string, string], far: number) {
  const dome = new THREE.SphereGeometry(far, 32, 20);
  const top = new THREE.Color(sky[0]), low = new THREE.Color(sky[1]), mixed = new THREE.Color();
  const tints: number[] = [];
  const place = dome.attributes.position;
  for (let i = 0; i < place.count; i += 1) {
    mixed.copy(low).lerp(top, Math.max(0, Math.min(1, place.getY(i) / far)) ** 0.55);
    tints.push(mixed.r, mixed.g, mixed.b);
  }
  dome.setAttribute("color", new THREE.Float32BufferAttribute(tints, 3));
  return dome;
}

/** Stars across the upper sky, always in the same places. `amount` is 0 to 1. */
export function starField(THREE: ThreeModule, amount: number, far: number) {
  const positions: number[] = [], tints: number[] = [], indices: number[] = [];
  const count = Math.round(amount * 900);
  const spread = (value: number) => { const x = Math.sin(value * 12_989.8) * 43_758.5453; return x - Math.floor(x); };
  for (let n = 0; n < count; n += 1) {
    const around = spread(n + 0.13) * Math.PI * 2, up = 0.02 + 0.98 * spread(n * 1.7 + 0.31);
    const flat = Math.sqrt(1 - up * up), reach = far * 0.97;
    const x = Math.cos(around) * flat, y = up, z = Math.sin(around) * flat;
    const bright = spread(n * 2.3 + 0.77);
    const size = far * (0.0007 + 0.0017 * bright ** 4);
    // A four-cornered spark, square to the viewer in the middle.
    const side = [-Math.sin(around), 0, Math.cos(around)], lift = [-Math.cos(around) * up, flat, -Math.sin(around) * up];
    const at = positions.length / 3;
    for (const [a, b] of [[1, 0], [0, 1], [-1, 0], [0, -1]]) positions.push(...[0, 1, 2].map((k) => [x, y, z][k] * reach + (side[k] * a + lift[k] * b) * size));
    const warm = spread(n * 3.1), level = 0.35 + 0.65 * bright;
    for (let corner = 0; corner < 4; corner += 1) tints.push(level * (0.8 + 0.2 * warm), level * 0.92, level * (1.05 - 0.2 * warm));
    indices.push(at, at + 1, at + 2, at, at + 2, at + 3);
  }
  const stars = new THREE.BufferGeometry();
  stars.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
  stars.setAttribute("color", new THREE.Float32BufferAttribute(tints, 3));
  stars.setIndex(indices);
  return stars;
}
