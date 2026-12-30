import type { Tone } from "../kit";
import type { Model, Speed, Way } from "./api";
export const WAYS: Record<Way, string>;
export function compared(speeds: Model["speeds"], way: Way): { tone: Tone; text: string } | null;
export function hits(speed: Speed): string;
export function pending(model: Pick<Model, "on" | "running" | "choice">): string;
