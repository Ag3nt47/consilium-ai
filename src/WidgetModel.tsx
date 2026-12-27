import { useEffect, useRef, useState, type MutableRefObject } from "react";
import type { ModelClip, ModelData, ModelPart } from "./genui.mjs";
import { eventsBetween, musicSeconds, musicWav, scheduleMusic, scheduleSound, soundWav } from "./model-audio.mjs";
import { soundOut } from "./sound-out";

/** What a model can be saved as, made when asked for. */
export interface ModelExports {
  stl(): Promise<string>;
  obj(): Promise<string>;
  /** glTF 2.0 as text, with the joints, the materials and every animation: what a game engine opens. */
  gltf(): Promise<string>;
  /** A video of every animation in turn, with its sounds and the music, at the size asked for. */
  video(size: VideoSize, progress: (done: number, of: number) => void): Promise<{ blob: Blob; extension: string }>;
}

import { VIDEO_SIZES, type VideoSize } from "./video-sizes";

const FALLBACK_COLORS = [0x38d7e8, 0x7ee081, 0xf2b84b, 0xb69cff, 0xf27ea9, 0x5fb0ff, 0xc9d36b, 0xf28b6b];
const SPEEDS = [0.25, 0.5, 1, 2];
/** Sides of a round solid at each level of detail: [sphere across, sphere down, around a cylinder, capsule cap, torus tube, torus ring, lathe]. */
const SEGMENTS = { low: [10, 6, 8, 2, 6, 14, 10], medium: [20, 12, 20, 5, 12, 32, 24], high: [32, 20, 40, 8, 20, 64, 48] } as const;
const VIDEO_TYPES = ["video/webm;codecs=vp9,opus", "video/webm;codecs=vp8,opus", "video/webm", "video/mp4"];
const VIDEO_FPS = 30;
/** A recording shows each animation for about this long, and never runs past the limit. */
const SHOW_SECONDS = 4;
const VIDEO_LIMIT_SECONDS = 90;
const degrees = (value: number) => (value * Math.PI) / 180;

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
function rippleCanvas(): HTMLCanvasElement {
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
function loftArrays(path: [number, number, number, number, number][], around: number, along: number) {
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
  let side = [1, 0, 0];
  // The surface picture is laid in squares: once around is one unit, and along is measured in girths.
  let girth = 0;
  for (const ring of rings) girth += (Math.PI * (ring[3] + ring[4])) / rings.length;
  const along_v: number[] = [0];
  for (let i = 1; i < rings.length; i += 1) along_v.push(along_v[i - 1] + Math.hypot(rings[i][0] - rings[i - 1][0], rings[i][1] - rings[i - 1][1], rings[i][2] - rings[i - 1][2]) / girth);
  const frames = rings.map((ring, i) => {
    const tangent = unit(sub(rings[Math.min(rings.length - 1, i + 1)], rings[Math.max(0, i - 1)]));
    // "Wide" is sideways and "tall" is up wherever the path is not itself going straight up.
    const sideways = cross([0, 1, 0], tangent);
    if (Math.hypot(sideways[0], sideways[1], sideways[2]) > 0.15) side = unit(sideways);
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
    const reach = Math.min(frame.wide, frame.tall);
    const steps = [Math.PI / 6, Math.PI / 3, Math.PI * 0.46];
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

/** What the card's buttons can ask of the scene while it is on screen. */
interface Rig {
  play(clip: string | null): void;
  setPaused(paused: boolean): void;
  setSpeed(speed: number): void;
  setWireframe(on: boolean): void;
  setTurning(on: boolean): void;
  setCartoon(on: boolean): void;
  setSound(on: boolean): void;
  setMusic(on: boolean): void;
  playSound(id: string): void;
  /** Wraps a picture the person chose over the model's patterned parts; null takes it off again. */
  setSkin(picture: HTMLCanvasElement | null): void;
}

/**
 * A 3D object drawn from a model widget's parts: drag to turn it, scroll to zoom. The parts are
 * checked numbers (genui.mjs); this file turns each one into a solid, hangs it from its parent,
 * and plays the model's animations, sounds and music. Nothing is loaded from the network or from
 * a file: a surface pattern is drawn here and a sound is made here. The scene exists only while
 * the card is on screen, so a long chat with many models never holds more than a few graphics
 * contexts, and it is drawn again only while something moves.
 */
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

/**
 * The colour a card is drawn on, for a video's background and for haze with no sky. The page gives
 * it in whatever notation the theme used, so a dot of it is painted and read back as plain red,
 * green and blue; a see-through colour is laid over the dark default.
 */
function paperOf(element: Element) {
  const dot = document.createElement("canvas");
  dot.width = dot.height = 1;
  const pen = dot.getContext("2d", { willReadFrequently: true });
  if (!pen) return "#0e141b";
  pen.fillStyle = "#0e141b";
  pen.fillRect(0, 0, 1, 1);
  pen.fillStyle = getComputedStyle(element.closest(".genui-canvas") ?? element).backgroundColor;
  pen.fillRect(0, 0, 1, 1);
  const [red, green, blue] = pen.getImageData(0, 0, 1, 1).data;
  return `rgb(${red}, ${green}, ${blue})`;
}

const VIDEO_STOPPED = "The video was stopped: the card was closed or replaced before it finished.";

/** What the person left switched on for a pinned card, by its id, for as long as the app is open. */
const listening = new Map<string, { sound: boolean; music: boolean }>();

export default function WidgetModel({ data, remember, exports, saveFile }: {
  data: ModelData;
  /** A pinned card's id: its Sound and Music switches are kept when a newer version takes its place. */
  remember?: string;
  exports: MutableRefObject<ModelExports | null>;
  /** Saves a file the card made: a download in a browser, a save dialog in the app. */
  saveFile: (filename: string, kind: string, blob: Blob) => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const rig = useRef<Rig | null>(null);
  const [visible, setVisible] = useState(false);
  const inView = useRef(false);
  const filmingNow = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const [triangles, setTriangles] = useState(0);
  const [clip, setClip] = useState<string | null>(data.animations[0]?.id ?? null);
  const [paused, setPaused] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [wireframe, setWireframe] = useState(false);
  const [turning, setTurning] = useState(false);
  const [cartoon, setCartoon] = useState(data.style === "cartoon");
  const [sound, setSound] = useState(() => (remember ? listening.get(remember)?.sound ?? false : false));
  const [music, setMusic] = useState(() => (remember ? listening.get(remember)?.music ?? false : false));
  useEffect(() => { if (remember) listening.set(remember, { sound, music }); }, [remember, sound, music]);
  const [saved, setSaved] = useState("");
  // What the buttons say, for a scene that is built after they were pressed.
  // A picture the person chose to wrap over the model. It is kept in memory for this card only:
  // the model's own data never holds a file or an address.
  const skin = useRef<HTMLCanvasElement | null>(null);
  const [skinName, setSkinName] = useState("");
  const chooser = useRef<HTMLInputElement>(null);
  const chooseSkin = async (file: File | undefined) => {
    if (!file) return;
    try {
      const picture = await createImageBitmap(file);
      const scale = Math.min(1, 2048 / Math.max(picture.width, picture.height));
      const canvas = document.createElement("canvas");
      canvas.width = Math.max(1, Math.round(picture.width * scale));
      canvas.height = Math.max(1, Math.round(picture.height * scale));
      canvas.getContext("2d")?.drawImage(picture, 0, 0, canvas.width, canvas.height);
      picture.close();
      skin.current = canvas;
      setSkinName(file.name);
      rig.current?.setSkin(canvas);
    } catch {
      setSkinName("");
    }
  };
  const wanted = useRef({ clip, paused, speed, wireframe, turning, cartoon, sound, music });
  wanted.current = { clip, paused, speed, wireframe, turning, cartoon, sound, music };

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const observer = new IntersectionObserver(([entry]) => {
      inView.current = entry.isIntersecting;
      if (entry.isIntersecting || !filmingNow.current) setVisible(entry.isIntersecting);
    }, { rootMargin: "200px" });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const element = host.current;
    if (!element || !visible) return;
    let disposed = false;
    const cleanups: Array<() => void> = [];
    const surfaces = new Map<string, { colour: HTMLCanvasElement; relief: HTMLCanvasElement }>();
    const skinned: { material: { map: unknown; bumpMap: unknown; needsUpdate: boolean }; map: unknown; relief: unknown; tiles: number }[] = [];
    setError(null);
    void (async () => {
      try {
        const [THREE, { OrbitControls }] = await Promise.all([import("three"), import("three/addons/controls/OrbitControls.js")]);
        if (disposed) return;
        const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
        renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
        renderer.outputColorSpace = THREE.SRGBColorSpace;
        element.replaceChildren(renderer.domElement);
        const scene = new THREE.Scene();
        const camera = new THREE.PerspectiveCamera(42, 1, 0.01, 100_000);
        const world = data.scene;
        const bright = world?.light ?? 1;
        const fill = new THREE.HemisphereLight(world?.sky ? world.sky[0] : 0xffffff, world?.sky ? 0x8a7a5c : 0x334455, (world ? 1.5 : 2.2) * bright);
        scene.add(fill);
        const key = new THREE.DirectionalLight(world ? 0xfff2dc : 0xffffff, (world ? 3.4 : 2.8) * bright);
        key.position.set(4, 7, 5);
        scene.add(key);
        if (world) {
          renderer.toneMapping = THREE.ACESFilmicToneMapping;
          renderer.toneMappingExposure = 1.05;
        }
        const controls = new OrbitControls(camera, renderer.domElement);
        controls.autoRotateSpeed = 1.6;
        // A browser engine keeps only so many 3D drawings alive and drops the oldest past that, which
        // could be the pinned card: a scene taken down gives its place back at once.
        cleanups.push(() => controls.dispose(), () => { key.shadow.map?.dispose(); renderer.forceContextLoss(); renderer.dispose(); }, () => element.replaceChildren());

        // Each part is a joint (where it sits and turns) holding its solid. A part with a parent
        // hangs from the parent's joint, so turning a thigh carries the shin and the foot.
        const [across, down, around, cap, tube, ring, lathe] = SEGMENTS[data.detail];
        const group = new THREE.Group();
        const joints = new Map<string, InstanceType<typeof THREE.Group>>();
        const materials: InstanceType<typeof THREE.MeshStandardMaterial>[] = [];
        const toons: InstanceType<typeof THREE.MeshToonMaterial>[] = [];
        const outlines: InstanceType<typeof THREE.Mesh>[] = [];
        const bands = new THREE.DataTexture(new Uint8Array([70, 70, 70, 255, 150, 150, 150, 255, 215, 215, 215, 255, 255, 255, 255, 255]), 4, 1);
        bands.minFilter = bands.magFilter = THREE.NearestFilter;
        bands.needsUpdate = true;
        // The line is the solid again, a little fatter and seen from inside.
        const inkWidth = { value: 0.01 };
        const ink = new THREE.MeshBasicMaterial({ color: 0x10141a, side: THREE.BackSide });
        ink.onBeforeCompile = (shader) => {
          shader.uniforms.inkWidth = inkWidth;
          shader.vertexShader = `uniform float inkWidth;\n${shader.vertexShader}`.replace("#include <begin_vertex>", "vec3 transformed = position + normalize(normal) * inkWidth;");
        };
        cleanups.push(() => bands.dispose(), () => ink.dispose());
        let count = 0;
        data.parts.forEach((part, index) => {
          let geometry: ConstructorParameters<typeof THREE.Mesh>[0] & { dispose(): void; index: { count: number } | null; attributes: Record<string, { count: number }> };
          if (part.shape === "box") geometry = new THREE.BoxGeometry(...part.size);
          else if (part.shape === "sphere") geometry = new THREE.SphereGeometry(part.radius, across, down);
          else if (part.shape === "cylinder") geometry = new THREE.CylinderGeometry(part.radiusTop, part.radius, part.height, around);
          else if (part.shape === "cone") geometry = new THREE.ConeGeometry(part.radius, part.height, around);
          else if (part.shape === "capsule") geometry = new THREE.CapsuleGeometry(part.radius, part.height, cap, Math.max(6, Math.round(around * 0.6)));
          else if (part.shape === "torus") geometry = new THREE.TorusGeometry(part.radius, part.tube, tube, ring);
          else if (part.shape === "lathe") geometry = new THREE.LatheGeometry(part.profile.map(([radius, y]) => new THREE.Vector2(radius, y)), lathe);
          else if (part.shape === "loft") {
            const made = loftArrays(part.path, Math.max(8, Math.round(around * 0.6)), data.detail === "low" ? 2 : data.detail === "medium" ? 4 : 7);
            const skin = new THREE.BufferGeometry();
            skin.setAttribute("position", new THREE.Float32BufferAttribute(made.positions, 3));
            skin.setAttribute("normal", new THREE.Float32BufferAttribute(made.normals, 3));
            skin.setAttribute("uv", new THREE.Float32BufferAttribute(made.uvs, 2));
            skin.setIndex(made.indices);
            geometry = skin as typeof geometry;
          } else {
            const outline = new THREE.Shape(part.outline.map(([x, y]) => new THREE.Vector2(x, y)));
            geometry = new THREE.ExtrudeGeometry(outline, { depth: part.depth, bevelEnabled: false });
          }
          if ((part.shape === "lathe" || part.shape === "cone") && (part.pattern === "noise" || part.pattern === "hide")) {
            // Grain is laid flat across a turned shape, seen from above: wrapped around it, it would draw rings.
            const place = geometry.attributes.position as unknown as { count: number; getX(i: number): number; getZ(i: number): number };
            let reach = 1e-6;
            for (let i = 0; i < place.count; i += 1) reach = Math.max(reach, Math.abs(place.getX(i)), Math.abs(place.getZ(i)));
            const flat: number[] = [];
            for (let i = 0; i < place.count; i += 1) flat.push(place.getX(i) / (2 * reach) + 0.5, place.getZ(i) / (2 * reach) + 0.5);
            (geometry as unknown as { setAttribute(name: string, value: unknown): void }).setAttribute("uv", new THREE.Float32BufferAttribute(flat, 2));
          }
          if (!part.scenery) count += (geometry.index ? geometry.index.count : geometry.attributes.position.count) / 3;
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
          // The cartoon look: flat bands of light, and a dark line around every solid.
          const toon = new THREE.MeshToonMaterial({ color: material.color, map: material.map, gradientMap: bands, side: THREE.DoubleSide });
          toons.push(toon);
          cleanups.push(() => toon.dispose());
          const mesh = new THREE.Mesh(geometry, material);
          // Ground turned on a lathe takes shadows but throws none: lit from low, it would shade itself in rings.
          mesh.receiveShadow = true;
          mesh.castShadow = !(part.scenery && part.shape === "lathe");
          material.shadowSide = toon.shadowSide = THREE.BackSide;
          mesh.userData.looks = [material, toon];
          if (!part.scenery) {
            const line = new THREE.Mesh(geometry, ink);
            line.name = "outline";
            line.visible = false;
            line.userData.skip = true;
            outlines.push(line);
            mesh.add(line);
          }
          mesh.name = `${part.name} solid`;
          mesh.position.set(...part.offset);
          mesh.scale.set(...part.scale);
          const joint = new THREE.Group();
          joint.name = part.name;
          joint.userData.skip = part.scenery;
          joint.position.set(...part.position);
          joint.rotation.set(degrees(part.rotation[0]), degrees(part.rotation[1]), degrees(part.rotation[2]));
          joint.add(mesh);
          joints.set(part.id, joint);
          cleanups.push(() => geometry.dispose(), () => material.dispose());
        });
        for (const part of data.parts) (part.parent ? joints.get(part.parent) ?? group : group).add(joints.get(part.id)!);
        scene.add(group);
        setTriangles(Math.round(count));

        group.updateMatrixWorld(true);
        // The view is framed on the model, not on the world around it.
        const bounds = new THREE.Box3();
        const own = data.parts.filter((part) => !part.scenery);
        for (const part of own.length ? own : data.parts) bounds.expandByObject(joints.get(part.id)!.children[0]);
        const extent = bounds.getSize(new THREE.Vector3());
        const centre = bounds.getCenter(new THREE.Vector3());
        const radius = Math.max(extent.x, extent.y, extent.z, 0.001);
        camera.near = radius / 1000;
        camera.far = radius * 100;
        camera.position.set(centre.x + radius * 1.5, centre.y + radius * 1.1, centre.z + radius * 1.9);
        controls.target.copy(centre);
        if (data.camera) {
          camera.position.set(...data.camera.from);
          controls.target.set(...data.camera.to);
        }
        controls.update();
        inkWidth.value = radius * 0.006;
        const far = radius * 60;
        let sea: InstanceType<typeof THREE.CanvasTexture> | null = null;
        if (world) {
          camera.far = radius * 200;
          const sun = new THREE.Vector3(...(world.sun ?? [4, 7, 5])).normalize();
          key.position.copy(centre).addScaledVector(sun, radius * 6);
          key.target.position.copy(centre);
          scene.add(key.target);
          if (world.shadows) {
            renderer.shadowMap.enabled = true;
            renderer.shadowMap.type = THREE.PCFSoftShadowMap;
            key.castShadow = true;
            key.shadow.mapSize.set(2048, 2048);
            const reach = radius * 2.2;
            Object.assign(key.shadow.camera, { left: -reach, right: reach, top: reach, bottom: -reach, near: radius * 0.1, far: radius * 14 });
            key.shadow.camera.updateProjectionMatrix();
            key.shadow.bias = -0.0005;
            key.shadow.normalBias = radius * 0.004;
          }
          if (world.sky) {
            const dome = new THREE.SphereGeometry(far, 32, 20);
            const top = new THREE.Color(world.sky[0]), low = new THREE.Color(world.sky[1]), mixed = new THREE.Color();
            const tints: number[] = [];
            const place = dome.attributes.position;
            for (let i = 0; i < place.count; i += 1) {
              mixed.copy(low).lerp(top, Math.max(0, Math.min(1, place.getY(i) / far)) ** 0.55);
              tints.push(mixed.r, mixed.g, mixed.b);
            }
            dome.setAttribute("color", new THREE.Float32BufferAttribute(tints, 3));
            const paint = new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.BackSide, fog: false, depthWrite: false, toneMapped: false });
            const sky = new THREE.Mesh(dome, paint);
            sky.position.copy(centre);
            const disc = new THREE.Mesh(new THREE.SphereGeometry(far * 0.035, 20, 12), new THREE.MeshBasicMaterial({ color: 0xfff4d2, fog: false, toneMapped: false }));
            disc.position.copy(centre).addScaledVector(sun, far * 0.92);
            scene.add(sky, disc);
            // The sky also lights the model and shows in what is glossy: eyes, teeth, the sea.
            const around = new THREE.Scene();
            around.add(new THREE.Mesh(dome, paint), new THREE.Mesh(disc.geometry, disc.material));
            around.children[1].position.copy(sun).multiplyScalar(far * 0.92);
            const baker = new THREE.PMREMGenerator(renderer);
            const lit = baker.fromScene(around, 0, radius * 0.1, far * 2);
            scene.environment = lit.texture;
            scene.environmentIntensity = 0.7;
            fill.intensity *= 0.45;
            cleanups.push(() => lit.dispose(), () => baker.dispose());
            cleanups.push(() => dome.dispose(), () => paint.dispose(), () => disc.geometry.dispose(), () => (disc.material as { dispose(): void }).dispose());
            if (world.haze > 0) scene.fog = new THREE.Fog(world.sky[1], radius * (10 - 7 * world.haze), far * (1.1 - 0.6 * world.haze));
          } else if (world.haze > 0) {
            // No sky to fade into: the distance fades into the colour the card is drawn on.
            scene.fog = new THREE.Fog(new THREE.Color(paperOf(element)), radius * (10 - 7 * world.haze), far * (1.1 - 0.6 * world.haze));
          }
          if (world.water) {
            sea = new THREE.CanvasTexture(rippleCanvas());
            sea.wrapS = sea.wrapT = THREE.RepeatWrapping;
            sea.repeat.set(far / radius, far / radius);
            const surface = new THREE.MeshStandardMaterial({ color: world.water.color, roughness: 0.1, metalness: 0.45, bumpMap: sea, bumpScale: 1.6, transparent: true, opacity: 0.94 });
            const plane = new THREE.Mesh(new THREE.CircleGeometry(far, 48), surface);
            plane.rotation.x = -Math.PI / 2;
            plane.position.set(centre.x, world.water.level, centre.z);
            plane.receiveShadow = true;
            scene.add(plane);
            const ripples = sea;
            cleanups.push(() => plane.geometry.dispose(), () => surface.dispose(), () => ripples.dispose());
          }
        }
        if (data.ground) {
          const grid = new THREE.GridHelper(radius * 4, 16, 0x5c7080, 0x33414d);
          grid.position.set(centre.x, bounds.min.y, centre.z);
          (grid.material as { transparent: boolean; opacity: number }).transparent = true;
          (grid.material as { transparent: boolean; opacity: number }).opacity = 0.55;
          scene.add(grid);
          cleanups.push(() => grid.dispose());
        }

        // Animations: every key is a turn in degrees or a place, at a time in seconds.
        const mixer = new THREE.AnimationMixer(group);
        const euler = new THREE.Euler();
        const turn = new THREE.Quaternion();
        const clips = new Map<string, { clip: ModelClip; made: InstanceType<typeof THREE.AnimationClip> }>();
        for (const clipData of data.animations) {
          const tracks = [];
          for (const track of clipData.tracks) {
            const joint = joints.get(track.part);
            if (!joint) continue;
            if (track.rotation) {
              const values: number[] = [];
              for (const [, x, y, z] of track.rotation) {
                turn.setFromEuler(euler.set(degrees(x), degrees(y), degrees(z)));
                values.push(turn.x, turn.y, turn.z, turn.w);
              }
              tracks.push(new THREE.QuaternionKeyframeTrack(`${joint.uuid}.quaternion`, track.rotation.map(([at]) => at), values));
            }
            if (track.position) {
              tracks.push(new THREE.VectorKeyframeTrack(`${joint.uuid}.position`, track.position.map(([at]) => at), track.position.flatMap(([, x, y, z]) => [x, y, z])));
            }
          }
          clips.set(clipData.id, { clip: clipData, made: new THREE.AnimationClip(clipData.name, clipData.duration, tracks) });
        }
        cleanups.push(() => mixer.stopAllAction());

        // Sound: made when asked for, and only after a click, since a page may not start sound by itself.
        const skins: { dispose(): void }[] = [];
        cleanups.push(() => { for (const texture of skins.splice(0)) texture.dispose(); });
        let master: GainNode | null = null;
        let musicBus: GainNode | null = null;
        let musicUntil = 0;
        let musicTimer = 0;
        // A page that keeps a list under this name is told each sound as it starts, so a recording
        // of the screen, which hears nothing, can be given the same sound afterwards.
        const noted = (kind: string, name = "") => {
          (window as unknown as { __consiliumSoundLog?: object[] }).__consiliumSoundLog?.push({ at: performance.now(), kind, name });
        };
        const hear = () => {
          const audio = soundOut();
          if (!master || master.context !== audio) {
            master = audio.createGain();
            master.gain.value = 0.8;
            master.connect(audio.destination);
          }
          return { audio, master };
        };
        const byId = new Map(data.sounds.map((item) => [item.id, item]));
        const fire = (id: string) => {
          const item = byId.get(id);
          if (!item) return;
          const live = hear();
          noted("sound", id);
          scheduleSound(live.audio, live.master, item, live.audio.currentTime + 0.01);
        };
        // The music is scheduled a loop ahead, so it never gaps while the page is busy.
        const keepMusic = () => {
          if (!data.music) return;
          const live = hear();
          if (!musicBus) { musicBus = live.audio.createGain(); musicBus.connect(live.master); }
          if (musicUntil < live.audio.currentTime) musicUntil = live.audio.currentTime + 0.05;
          while (musicUntil < live.audio.currentTime + 1.5) musicUntil = scheduleMusic(live.audio, musicBus, data.music, musicUntil);
        };
        const stopMusic = () => {
          if (musicTimer) noted("music-off");
          window.clearInterval(musicTimer);
          musicTimer = 0;
          musicUntil = 0;
          // What is already scheduled is cut by taking the music's own line out; a sound effect plays on.
          if (musicBus) { musicBus.disconnect(); musicBus = null; }
        };
        const startMusic = () => {
          if (!data.music || musicTimer) return;
          noted("music-on");
          keepMusic();
          musicTimer = window.setInterval(keepMusic, 400);
        };
        cleanups.push(() => { master?.disconnect(); master = null; });
        cleanups.push(stopMusic);

        // Drawn only while something moves: a still model costs nothing.
        let action: ReturnType<typeof mixer.clipAction> | null = null;
        let playing: ModelClip | null = null;
        let played = 0;
        let soundOn = false;
        let frame = 0;
        let last = 0;
        let capturing = false;
        let offline = false;
        let seconds = 0;
        const draw = () => {
          if (sea) sea.offset.set(seconds * 0.012, seconds * 0.02);
          renderer.render(scene, camera);
        };
        const moving = () => capturing || controls.autoRotate || Boolean(action && !action.paused && action.isRunning());
        const tick = (now: number) => {
          frame = 0;
          if (offline) return;
          const step = Math.min(0.1, last ? (now - last) / 1000 : 0);
          last = now;
          seconds += step;
          if (action && playing && !action.paused) {
            const before = played;
            mixer.update(step);
            played += step * mixer.timeScale;
            if (soundOn) for (const event of eventsBetween(playing, before, played)) fire(event.sound);
          }
          if (controls.autoRotate) controls.update();
          draw();
          if (moving()) frame = requestAnimationFrame(tick);
          else last = 0;
        };
        const wake = () => { if (!frame && moving()) frame = requestAnimationFrame(tick); else if (!frame) draw(); };
        cleanups.push(() => cancelAnimationFrame(frame));
        const play = (id: string | null) => {
          const next = id ? clips.get(id) : undefined;
          const before = action;
          playing = next?.clip ?? null;
          played = 0;
          if (!next) {
            mixer.stopAllAction();
            action = null;
            return wake();
          }
          action = mixer.clipAction(next.made);
          action.reset();
          action.setLoop(next.clip.loop ? THREE.LoopRepeat : THREE.LoopOnce, Infinity);
          action.clampWhenFinished = true;
          action.play();
          if (before && before !== action) action.crossFadeFrom(before, 0.25, false);
          wake();
        };
        const resize = () => {
          if (capturing) return;
          const width = Math.max(1, element.clientWidth);
          const height = Math.max(1, element.clientHeight);
          renderer.setSize(width, height, false);
          camera.aspect = width / height;
          camera.updateProjectionMatrix();
          draw();
        };
        controls.addEventListener("change", () => { if (!frame) draw(); });
        const sized = new ResizeObserver(resize);
        sized.observe(element);
        cleanups.push(() => sized.disconnect());
        resize();

        rig.current = {
          play,
          setPaused: (on) => { if (action) action.paused = on; wake(); },
          setSpeed: (value) => { mixer.timeScale = value; },
          setWireframe: (on) => { for (const material of [...materials, ...toons]) material.wireframe = on; wake(); },
          setCartoon: (on) => {
            group.traverse((object) => { const looks = object.userData.looks; if (looks) (object as InstanceType<typeof THREE.Mesh>).material = looks[on ? 1 : 0]; });
            for (const line of outlines) line.visible = on;
            wake();
          },
          setTurning: (on) => { controls.autoRotate = on; wake(); },
          setSound: (on) => { soundOn = on; if (on) hear(); },
          setMusic: (on) => (on ? startMusic() : stopMusic()),
          playSound: fire,
          setSkin: (picture) => {
            for (const texture of skins.splice(0)) texture.dispose();
            skinned.forEach((entry, index) => {
              let map = entry.map;
              if (picture) {
                const texture = new THREE.CanvasTexture(picture);
                texture.colorSpace = THREE.SRGBColorSpace;
                texture.wrapS = texture.wrapT = THREE.RepeatWrapping;
                texture.anisotropy = 8;
                texture.repeat.set(entry.tiles, entry.tiles);
                skins.push(texture);
                map = texture;
              }
              entry.material.map = map;
              // A photograph brings its own detail: the drawn pattern's relief would show through it.
              entry.material.bumpMap = picture ? null : entry.relief;
              entry.material.needsUpdate = true;
              toons[materials.indexOf(entry.material as never)].map = map as never;
              toons[materials.indexOf(entry.material as never)].needsUpdate = true;
              void index;
            });
            wake();
          },
        };
        if (skin.current) rig.current.setSkin(skin.current);
        cleanups.push(() => { rig.current = null; });
        const now = wanted.current;
        mixer.timeScale = now.speed;
        rig.current.setWireframe(now.wireframe);
        rig.current.setTurning(now.turning);
        rig.current.setCartoon(now.cartoon);
        // Switches left on by the version this card replaced: sound was already started by a click then.
        if (now.sound) rig.current.setSound(true);
        if (now.music && data.music) rig.current.setMusic(true);
        play(now.clip);
        if (action && now.paused) (action as { paused: boolean }).paused = true;

        // A recording: every animation in turn at a fixed size, with its sounds and the music,
        // over the colour the card is drawn on.
        // What a video shows: every animation in turn. A movement that plays once is shown whole;
        // one that loops, for whole turns of it.
        const showreel = () => {
          const list: (ModelClip | null)[] = data.animations.length ? data.animations : [null];
          // Each animation gets a few seconds: a loop whole turns of itself, a one-off its length
          // and a breath after. None gets more than its share of the limit, so a long one is cut.
          const share = VIDEO_LIMIT_SECONDS / list.length;
          const each = Math.min(SHOW_SECONDS, share);
          return list.map((item) => ({
            clip: item,
            seconds: Math.min(share, item ? (item.loop ? Math.max(1, Math.round(each / item.duration)) * item.duration : item.duration + 0.6) : each),
          }));
        };
        const filming = (size: VideoSize, on: boolean) => {
          capturing = on;
          if (on) {
            // A video has no page behind it, so without a sky it gets the colour the card is drawn on.
            if (!world?.sky) scene.background = new THREE.Color(paperOf(element));
            renderer.setPixelRatio(1);
            renderer.setSize(VIDEO_SIZES[size][0], VIDEO_SIZES[size][1], false);
            camera.aspect = VIDEO_SIZES[size][0] / VIDEO_SIZES[size][1];
            camera.updateProjectionMatrix();
            if (key.castShadow && size === "4K") { key.shadow.mapSize.set(4096, 4096); key.shadow.map?.dispose(); key.shadow.map = null; }
            return;
          }
          scene.background = null;
          if (key.castShadow) { key.shadow.mapSize.set(2048, 2048); key.shadow.map?.dispose(); key.shadow.map = null; }
          renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
          if (!disposed) {
            resize();
            play(wanted.current.clip);
            if (action && wanted.current.paused) (action as { paused: boolean }).paused = true;
          }
        };

        // The careful way, where the browser engine can encode by itself: each frame is drawn and
        // encoded in its own time, so the video is smooth at any size on any computer, and the
        // sound is rendered beside it rather than recorded.
        const renderVideo = async (size: VideoSize, progress: (done: number, of: number) => void) => {
          const [width, height] = VIDEO_SIZES[size];
          const { Muxer, ArrayBufferTarget } = await import("webm-muxer");
          const reel = showreel();
          const total = reel.reduce((sum, part) => sum + part.seconds, 0);
          const withSound = data.sounds.length > 0 || Boolean(data.music);
          const target = new ArrayBufferTarget();
          const muxer = new Muxer({
            target, video: { codec: "V_VP9", width, height, frameRate: VIDEO_FPS },
            ...(withSound ? { audio: { codec: "A_OPUS", sampleRate: 48_000, numberOfChannels: 2 } } : {}),
          });
          let failed: unknown = null;
          const pictures = new VideoEncoder({ output: (chunk, meta) => muxer.addVideoChunk(chunk, meta), error: (reason) => { failed = reason; } });
          pictures.configure({ codec: size === "4K" ? "vp09.00.51.08" : "vp09.00.41.08", width, height, framerate: VIDEO_FPS, bitrate: size === "4K" ? 32e6 : size === "1080p" ? 12e6 : 6e6 });
          const wasSpeed = mixer.timeScale;
          offline = true;
          filming(size, true);
          mixer.timeScale = 1;
          try {
            const frames = Math.round(total * VIDEO_FPS);
            let part = -1, until = 0;
            for (let index = 0; index < frames && !disposed; index += 1) {
              const now = index / VIDEO_FPS;
              if (now >= until - 1e-6 && part < reel.length - 1) {
                part += 1;
                until += reel[part].seconds;
                play(reel[part].clip?.id ?? null);
              } else {
                mixer.update(1 / VIDEO_FPS);
              }
              seconds += 1 / VIDEO_FPS;
              if (controls.autoRotate) controls.update(1 / VIDEO_FPS);
              draw();
              const picture = new VideoFrame(renderer.domElement, { timestamp: Math.round(now * 1e6), duration: Math.round(1e6 / VIDEO_FPS) });
              pictures.encode(picture, { keyFrame: index % (VIDEO_FPS * 2) === 0 });
              picture.close();
              if (failed) throw failed;
              // Let the encoder catch up, and the page breathe.
              while (pictures.encodeQueueSize > 2) await new Promise((resolve) => window.setTimeout(resolve, 4));
              if (index % 5 === 0) { progress(index, frames); await new Promise((resolve) => window.setTimeout(resolve, 0)); }
            }
            if (disposed) throw new Error(VIDEO_STOPPED);
            await pictures.flush();
            if (withSound) {
              const board = new OfflineAudioContext(2, Math.ceil(48_000 * total), 48_000);
              const level = board.createGain();
              level.gain.value = 0.8;
              level.connect(board.destination);
              if (data.music) for (let at = 0; at < total;) at = scheduleMusic(board, level, data.music, at);
              let from = 0;
              for (const piece of reel) {
                if (piece.clip) for (const event of eventsBetween(piece.clip, 0, piece.seconds)) { const item = byId.get(event.sound); if (item) scheduleSound(board, level, item, from + event.at); }
                from += piece.seconds;
              }
              const mixed = await board.startRendering();
              const voice = new AudioEncoder({ output: (chunk, meta) => muxer.addAudioChunk(chunk, meta), error: (reason) => { failed = reason; } });
              voice.configure({ codec: "opus", sampleRate: 48_000, numberOfChannels: 2, bitrate: 192_000 });
              const left = mixed.getChannelData(0), right = mixed.getChannelData(1);
              for (let at = 0; at < mixed.length; at += 4800) {
                const length = Math.min(4800, mixed.length - at);
                const both = new Float32Array(length * 2);
                both.set(left.subarray(at, at + length), 0);
                both.set(right.subarray(at, at + length), length);
                const sample = new AudioData({ format: "f32-planar", sampleRate: 48_000, numberOfFrames: length, numberOfChannels: 2, timestamp: Math.round((at / 48_000) * 1e6), data: both });
                voice.encode(sample);
                sample.close();
              }
              await voice.flush();
              voice.close();
              if (failed) throw failed;
            }
            muxer.finalize();
            progress(frames, frames);
          } finally {
            if (pictures.state !== "closed") pictures.close();
            mixer.timeScale = wasSpeed;
            offline = false;
            filming(size, false);
            if (!disposed) wake();
          }
          return { blob: new Blob([target.buffer], { type: "video/webm" }), extension: "webm" };
        };

        // The plain way, for an engine that cannot encode by itself: the screen is recorded while
        // the animations play. It is only as smooth as this computer can draw at that size.
        const recordVideo = async (size: VideoSize, progress: (done: number, of: number) => void) => {
          const type = VIDEO_TYPES.find((name) => MediaRecorder.isTypeSupported(name));
          if (!type) throw new Error("This computer's browser engine cannot record video.");
          const live = hear();
          const tap = live.audio.createMediaStreamDestination();
          live.master.connect(tap);
          filming(size, true);
          const wasSound = soundOn;
          const hadMusic = Boolean(musicTimer);
          soundOn = true;
          startMusic();
          const stream = new MediaStream([...renderer.domElement.captureStream(VIDEO_FPS).getVideoTracks(), ...tap.stream.getAudioTracks()]);
          const recorder = new MediaRecorder(stream, { mimeType: type, videoBitsPerSecond: size === "4K" ? 32e6 : size === "1080p" ? 12e6 : 6e6 });
          const chunks: Blob[] = [];
          recorder.ondataavailable = (event) => { if (event.data.size) chunks.push(event.data); };
          const stopped = new Promise<void>((resolve) => { recorder.onstop = () => resolve(); });
          const reel = showreel();
          // Filmed at the speed it was made for, whatever the Speed box says.
          const speedWas = mixer.timeScale;
          mixer.timeScale = 1;
          try {
            recorder.start(250);
            for (const [index, piece] of reel.entries()) {
              if (disposed) break;
              progress(index, reel.length);
              play(piece.clip?.id ?? null);
              await new Promise<void>((resolve) => window.setTimeout(resolve, piece.seconds * 1000));
            }
            if (disposed) throw new Error(VIDEO_STOPPED);
          } finally {
            mixer.timeScale = speedWas;
            live.master.disconnect(tap);
            if (recorder.state !== "inactive") recorder.stop();
            await stopped;
            soundOn = wasSound;
            if (!hadMusic) stopMusic();
            filming(size, false);
          }
          return { blob: new Blob(chunks, { type }), extension: type.startsWith("video/mp4") ? "mp4" : "webm" };
        };
        const video: ModelExports["video"] = async (size, progress) => {
          const [width, height] = VIDEO_SIZES[size];
          const able = typeof VideoEncoder !== "undefined" && typeof AudioEncoder !== "undefined"
            && (await VideoEncoder.isConfigSupported({ codec: size === "4K" ? "vp09.00.51.08" : "vp09.00.41.08", width, height }).catch(() => ({ supported: false }))).supported;
          // The scene is kept while a video is made, even if its card scrolls out of sight.
          filmingNow.current = true;
          try {
            return await (able ? renderVideo(size, progress) : recordVideo(size, progress));
          } finally {
            filmingNow.current = false;
            if (!inView.current) setVisible(false);
          }
        };

        // A file holds the model itself, at rest and in its plain surfaces: not the world around
        // it, not the cartoon line, and not wherever an animation had reached.
        const still = async <T,>(make: () => T | Promise<T>): Promise<T> => {
          const was = action;
          // Stopping every animation also rewinds and unpauses the one playing: both are put back after.
          const at = was ? { time: was.time, paused: was.paused } : null;
          mixer.stopAllAction();
          const apart: { object: InstanceType<typeof THREE.Object3D>; parent: InstanceType<typeof THREE.Object3D> }[] = [];
          group.traverse((object) => { if (object.userData.skip && object.parent) apart.push({ object, parent: object.parent }); });
          for (const { object } of apart) object.removeFromParent();
          rig.current?.setCartoon(false);
          group.updateMatrixWorld(true);
          try { return await make(); } finally {
            for (const { object, parent } of apart) parent.add(object);
            rig.current?.setCartoon(wanted.current.cartoon);
            if (was && at) { was.play(); was.time = at.time; was.paused = at.paused; wake(); }
          }
        };
        exports.current = {
          stl: () => still(async () => new (await import("three/addons/exporters/STLExporter.js")).STLExporter().parse(group)),
          obj: () => still(async () => new (await import("three/addons/exporters/OBJExporter.js")).OBJExporter().parse(group)),
          gltf: () => still(async () => {
            const { GLTFExporter } = await import("three/addons/exporters/GLTFExporter.js");
            const made = await new GLTFExporter().parseAsync(group, { binary: false, animations: [...clips.values()].map((item) => item.made) });
            return JSON.stringify(made);
          }),
          video,
        };
        cleanups.push(() => { exports.current = null; });
        if (disposed) for (const cleanup of cleanups.splice(0).reverse()) cleanup();
      } catch (reason) {
        if (!disposed) setError(reason instanceof Error ? reason.message : "This model could not be drawn.");
      }
    })();
    return () => {
      disposed = true;
      for (const cleanup of cleanups.splice(0).reverse()) cleanup();
    };
  }, [data, exports, visible]);

  const saveWav = async (name: string, make: () => Promise<Uint8Array>) => {
    try {
      const bytes = await make();
      saveFile(`${name}.wav`, "WAV sound", new Blob([bytes.buffer as ArrayBuffer], { type: "audio/wav" }));
      setSaved("");
    } catch {
      setSaved("That sound could not be made on this computer.");
    }
  };
  const stem = (text: string) => text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "sound";
  const count = data.animations.length;

  return (
    <div className="genui-model">
      <div ref={host} className="genui-model-view" role="img"
        aria-label={`3D model with ${data.parts.length} parts${count ? ` and ${count} animation${count === 1 ? "" : "s"}` : ""}. Drag to turn it, scroll to zoom.`} />
      {error && <div className="genui-error" role="alert">{error}</div>}
      {count > 0 && (
        <div className="genui-model-row" role="group" aria-label="Animations">
          {data.animations.map((item) => (
            <button key={item.id} type="button" className="btn small-btn" aria-pressed={clip === item.id}
              onClick={() => { setClip(item.id); setPaused(false); rig.current?.play(item.id); }}>{item.name}</button>
          ))}
          <button type="button" className="btn small-btn" aria-pressed={clip === null} data-chat-hint="Stand still, as the model was built."
            onClick={() => { setClip(null); rig.current?.play(null); }}>Rest</button>
          <button type="button" className="btn small-btn" disabled={clip === null} aria-label={paused ? "Play" : "Pause"}
            onClick={() => { setPaused(!paused); rig.current?.setPaused(!paused); }}>{paused ? "▶ Play" : "❚❚ Pause"}</button>
          <label className="genui-model-speed">
            Speed
            <select value={speed} onChange={(event) => { const value = Number(event.target.value); setSpeed(value); rig.current?.setSpeed(value); }}>
              {SPEEDS.map((value) => <option key={value} value={value}>{value}×</option>)}
            </select>
          </label>
        </div>
      )}
      <div className="genui-model-row" role="group" aria-label="View">
        <button type="button" className="btn small-btn" aria-pressed={wireframe} data-chat-hint="Show the triangles the model is made of."
          onClick={() => { setWireframe(!wireframe); rig.current?.setWireframe(!wireframe); }}>Wireframe</button>
        <button type="button" className="btn small-btn" aria-pressed={cartoon} data-chat-hint="Draw it as a cartoon: flat bands of light and a dark outline."
          onClick={() => { setCartoon(!cartoon); rig.current?.setCartoon(!cartoon); }}>Cartoon</button>
        <button type="button" className="btn small-btn" aria-pressed={turning} data-chat-hint="Turn the model slowly, to see it from every side."
          onClick={() => { setTurning(!turning); rig.current?.setTurning(!turning); }}>Turn</button>
        {data.sounds.length > 0 && count > 0 && (
          <button type="button" className="btn small-btn" aria-pressed={sound} data-chat-hint="Play each animation's sounds as it moves."
            onClick={() => { setSound(!sound); rig.current?.setSound(!sound); }}>Sound</button>
        )}
        {data.music && (
          <button type="button" className="btn small-btn" aria-pressed={music} data-chat-hint={`Play the music${data.music.name ? `: ${data.music.name}` : ""}.`}
            onClick={() => { setMusic(!music); rig.current?.setMusic(!music); }}>Music</button>
        )}
        {data.parts.some((part) => !part.scenery && part.pattern !== "none") && (
          <>
            <input ref={chooser} type="file" accept="image/png,image/jpeg,image/webp" hidden
              onChange={(event) => { void chooseSkin(event.target.files?.[0]); event.target.value = ""; }} />
            <button type="button" className="btn small-btn" aria-pressed={Boolean(skinName)} title={skinName || undefined}
              data-chat-hint="Wrap a picture from this computer over the model's patterned parts. It is not sent to any AI."
              onClick={() => { if (skinName) { skin.current = null; setSkinName(""); rig.current?.setSkin(null); } else chooser.current?.click(); }}>
              {skinName ? "Remove skin image" : "Skin image"}
            </button>
          </>
        )}
        <span className="genui-model-facts">
          {triangles.toLocaleString()} triangles · {data.parts.length} parts{count ? ` · ${count} animation${count === 1 ? "" : "s"}` : ""}
        </span>
      </div>
      {(data.sounds.length > 0 || data.music) && (
        <details className="genui-model-sounds">
          <summary>Sounds{data.sounds.length ? ` (${data.sounds.length})` : ""}{data.music ? " and music" : ""}</summary>
          <ul>
            {data.sounds.map((item) => (
              <li key={item.id}>
                <span>{item.name} <small>{item.duration.toFixed(2)} s · {item.layers.map((layer) => layer.wave).join(" + ")}</small></span>
                <button type="button" className="btn small-btn" aria-label={`Play ${item.name}`} onClick={() => rig.current?.playSound(item.id)}>▶</button>
                <button type="button" className="btn small-btn" aria-label={`Save ${item.name} as a WAV file`} onClick={() => void saveWav(stem(item.name), () => soundWav(item))}>Save WAV</button>
              </li>
            ))}
            {data.music && (
              <li>
                <span>{data.music.name || "Music"} <small>{data.music.tempo} beats a minute · one loop is {musicSeconds(data.music).toFixed(1)} s</small></span>
                <button type="button" className="btn small-btn" aria-pressed={music} aria-label="Play the music" onClick={() => { setMusic(!music); rig.current?.setMusic(!music); }}>{music ? "■" : "▶"}</button>
                <button type="button" className="btn small-btn" aria-label="Save one loop of the music as a WAV file" onClick={() => void saveWav(stem(data.music?.name || "music"), () => musicWav(data.music!))}>Save WAV</button>
              </li>
            )}
          </ul>
        </details>
      )}
      {saved && <div className="genui-note" role="status">{saved}</div>}
      {data.note && <small>{data.note}</small>}
    </div>
  );
}
