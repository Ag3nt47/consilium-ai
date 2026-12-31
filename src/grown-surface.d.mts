import type { ModelPart } from "./genui.mjs";
export interface SurfacePixels { colour: Uint8ClampedArray; relief: Uint8ClampedArray; size: number }
export function growSurface(part: Pick<ModelPart, "pattern" | "shape" | "color2">, base: string, seed: number, size?: number): Generator<undefined, SurfacePixels>;
