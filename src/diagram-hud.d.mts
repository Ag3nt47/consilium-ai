import type { Widget } from "./genui.mjs";
import type { SceneMessage } from "./scene.mjs";

export function diagramPng(svg: SVGSVGElement): Promise<string>;
export function modelPng(frame: HTMLCanvasElement, background: string): string;
export function snapshotScene(card: Widget, image: string): { ok: true; scene: Extract<SceneMessage, { type: "SCENE_SPAWN" }> } | { ok: false; reason: string };
