import { command } from "../backend";
import type { Card } from "./pool.mjs";

export type Heat = "unknown" | "normal" | "warm" | "hot";
export type Why = "battery" | "saver" | "heat" | "busy";
export type Reading = {
  supply: { battery: boolean | null; percent: number | null; on_battery: boolean | null; saver: boolean | null };
  heat: Heat; celsius: number | null; watts: number | null; cards: Card[];
};
export type MeshComputer = {
  node: string; name: string; connected: boolean;
  /** Null: its version does not say, or every switch there is off. */
  word: { reading?: Reading | null; lends: boolean; votes: boolean } | null;
  strain: Why | null; models: string[]; cores: number | null; total_memory_mb: number | null; free_memory_mb: number | null;
};
export type MeshMove = { at: number; agent: string; node: string; why: Why; worked: boolean | null; took_ms: number | null };
export type MeshView = {
  name: string; here: Reading; strain: Why | null; lends: boolean; answering: number;
  settings: { battery_below: number }; computers: MeshComputer[]; moves: MeshMove[];
};

// Invented for the browser demo: a laptop on battery, a desktop that takes work, and one that keeps quiet.
let below = 50;
const start = Date.now();
const reading = (percent: number | null, on_battery: boolean, heat: Heat, celsius: number, cards: Card[] = [], watts: number | null = null): Reading =>
  ({ supply: { battery: percent !== null, percent, on_battery, saver: percent === null ? null : false }, heat, celsius, watts, cards });
const demo = (): MeshView => {
  const here = reading(38, true, "warm", 84, [], 21), low = 38 <= below;
  return {
    name: "travel-laptop", here, strain: low ? "battery" : null, lends: false, answering: 0, settings: { battery_below: below },
    computers: [
      {
        node: "demo-studio", name: "studio-desktop", connected: true, strain: null, models: ["qwen3:8b"], cores: 16, total_memory_mb: 65_536, free_memory_mb: 41_200,
        word: { lends: true, votes: true, reading: reading(null, false, "normal", 52, [{ name: "Example graphics 16 GB", total_mb: 16_384, free_mb: 14_900, celsius: 44, watts: 31 }]) },
      },
      {
        node: "demo-office", name: "office-mini", connected: true, strain: null, models: [], cores: 8, total_memory_mb: 32_768, free_memory_mb: 9_800,
        word: { lends: false, votes: true, reading: reading(null, false, "normal", 47, [{ name: "Example graphics 8 GB", total_mb: 8_192, free_mb: 7_300, celsius: 40, watts: null }]) },
      },
      { node: "demo-old", name: "old-tower", connected: true, strain: null, models: [], cores: 4, total_memory_mb: 16_384, free_memory_mb: 6_100, word: null },
      { node: "demo-shelf", name: "shelf-server", connected: false, strain: null, models: [], cores: null, total_memory_mb: null, free_memory_mb: null, word: null },
    ],
    moves: low ? [
      { at: start - 180_000, agent: "qwen", node: "demo-studio", why: "battery", worked: true, took_ms: 9_400 },
      { at: start - 1_260_000, agent: "qwen", node: "demo-studio", why: "heat", worked: false, took_ms: 2_100 },
    ] : [],
  };
};

export const meshView = command<object, MeshView>("mesh_view", demo);
export const saveMeshSettings = command<{ settings: { battery_below: number } }, void>("mesh_settings", ({ settings }) => { below = settings.battery_below; });
