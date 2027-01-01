import { command } from "../backend";
import type { CommandMap, Plan, ProjectMap } from "./map.mjs";
import { demoCommand, demoMap, demoPlan } from "./demo";

export interface MapSummary { id: string; name: string; conversation: string; made_at: number; goal: string; label: string; files: number; parts: number; packages: number; brief: string }

let kept: ProjectMap[] | null = null;
const maps = () => (kept ??= [demoMap()]);
const one = (id: string) => {
  const found = maps().find((map) => map.id === id);
  if (!found) throw new Error("That map is not kept any more. Make it again.");
  return found;
};

export const listMaps = command<object, MapSummary[]>("deconstruct_list", () => maps().map((map) => ({
  id: map.id, name: map.name, conversation: map.conversation, made_at: map.made_at, goal: map.goal, label: map.source.label,
  files: map.files.length, parts: map.parts.length, packages: map.packages.length, brief: "",
})));
export const readMap = command<{ id: string }, ProjectMap>("deconstruct_read", ({ id }) => one(id));
export const runMap = command<{ conversation: string; target: string; goal: string }, { id: string | null; asked: string | null }>("deconstruct_run", ({ target, goal }) => {
  if (/github\.com\/|^[\w-]+\/[\w.-]+$/.test(target)) return { id: null, asked: target.replace(/^https?:\/\/github\.com\//, "") };
  if (target.trim()) throw new Error("The browser demo has one made-up project and no folders. In the app this reads your project.");
  const map = { ...demoMap(), id: Math.random().toString(16).slice(2, 14).padEnd(12, "0"), goal, made_at: Date.now() };
  kept = [map, ...maps()];
  return { id: map.id, asked: null };
});
export const readCommand = command<{ text: string }, CommandMap>("deconstruct_command", () => demoCommand());
export const planParts = command<{ id: string; parts: string[]; goal: string; includeImages: boolean }, { plan: Plan; text: string }>("deconstruct_plan", ({ id, parts, goal, includeImages }) => demoPlan(one(id), parts, goal, includeImages));
export const askCopy = command<{ conversation: string; id: string; parts: string[]; goal: string; includeImages: boolean; previewDigest: string }, string>("deconstruct_ask_copy", () => {
  throw new Error("The browser demo writes no files. In the app this puts a request in the chat, and your answer there makes the copy.");
});
export const forgetMap = command<{ id: string }, void>("deconstruct_forget", ({ id }) => { kept = maps().filter((map) => map.id !== id); });
