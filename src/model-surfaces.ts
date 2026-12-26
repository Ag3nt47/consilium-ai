// Paints the skins of 3D models before they are built, in short steps, so that the window keeps
// answering while a painted model is drawn for the first time.
import type { ModelData, ModelPart } from "./genui.mjs";
import { growSurface, type SurfacePixels } from "./grown-surface.mjs";

export interface Surface { colour: HTMLCanvasElement; relief: HTMLCanvasElement }
/** The painted surfaces of the models about to be built, by `surfaceKey`. */
export type Surfaces = Map<string, Surface>;

const FALLBACK_COLORS = ["#38d7e8", "#7ee081", "#f2b84b", "#b69cff", "#f27ea9", "#5fb0ff", "#c9d36b", "#f28b6b"];
/** A part's own colour, or the one its place in the model gives it. */
export const baseColor = (part: ModelPart, index: number) => part.color || FALLBACK_COLORS[index % FALLBACK_COLORS.length];

const isGrown = (part: ModelPart) => part.pattern === "hide" || part.pattern === "noise" || part.pattern === "scales";

/** The grown surface of each part that has one. Parts that look the same share one, numbered in the order the looks appear. */
export function surfaceKeys(parts: readonly ModelPart[]) {
  const looks = new Map<string, number>();
  return parts.map((part, index) => {
    if (!isGrown(part)) return null;
    const base = baseColor(part, index), look = `${part.pattern}|${base}|${part.color2}|${part.shape === "loft"}`;
    if (!looks.has(look)) looks.set(look, looks.size);
    const seed = looks.get(look)!;
    return { key: `${look}|${seed}`, base, seed };
  });
}

const canvasOf = (pixels: Uint8ClampedArray, size: number) => {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = size;
  const paint = canvas.getContext("2d");
  if (paint) {
    const image = paint.createImageData(size, size);
    image.data.set(pixels);
    paint.putImageData(image, 0, 0);
  }
  return canvas;
};
const surfaceOf = ({ colour, relief, size }: SurfacePixels): Surface => ({ colour: canvasOf(colour, size), relief: canvasOf(relief, size) });

/**
 * Surfaces already grown. A scene is built again whenever its card scrolls back into view or a
 * newer version takes its place: the pictures are the same each time, so they are kept.
 */
const GROWN: Surfaces = new Map();
const keep = (key: string, surface: Surface) => {
  // Asked for again: it becomes the newest, so the ones dropped are the ones longest unused.
  GROWN.delete(key);
  GROWN.set(key, surface);
  if (GROWN.size > 24) GROWN.delete(GROWN.keys().next().value as string);
  return surface;
};

/** How long the window may be held up at a time. */
const STEP_MS = 12;
const breathe = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** Every surface these models need. Gives up, with what it has, once `wanted` says no. */
export async function prepareSurfaces(models: Iterable<ModelData>, wanted: () => boolean): Promise<Surfaces> {
  const ready: Surfaces = new Map();
  let since = performance.now();
  for (const model of models) {
    const keys = surfaceKeys(model.parts);
    for (const [index, found] of keys.entries()) {
      if (!found || ready.has(found.key)) continue;
      const kept = GROWN.get(found.key);
      if (kept) { ready.set(found.key, keep(found.key, kept)); continue; }
      const growing = growSurface(model.parts[index], found.base, found.seed);
      let step = growing.next();
      while (!step.done) {
        if (performance.now() - since > STEP_MS) {
          await breathe();
          if (!wanted()) return ready;
          since = performance.now();
        }
        step = growing.next();
      }
      ready.set(found.key, keep(found.key, surfaceOf(step.value)));
    }
  }
  return ready;
}
