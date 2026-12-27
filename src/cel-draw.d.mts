import type { Drawing, DrawingsData } from "./genui.mjs";

/** How a drawing is drawn when it is not finished: as pencil on paper. */
export interface PencilLook { /** The colour of the pencil. */ pencil: string; paper: string }
export interface Pose { cels?: Record<string, string>; parts?: Record<string, { x: number; y: number; turn: number; sx: number; sy: number }>; wind?: number }
export function drawDrawing(pen: CanvasRenderingContext2D, sheet: Pick<DrawingsData, "palette">, drawing: Drawing, pose?: Pose, at?: number, look?: PencilLook): void;
