import { command } from "../backend";

export interface Price { read: number; written: number }
export interface Limits { all: number | null; each: Record<string, number>; prices: Record<string, Price>; money: number | null }
export interface Used { answers: number; read: number; written: number }
export interface Projection { agent: string; local: boolean; from_answers: number; read: number | null; written: number | null; money: number | null; over: string | null }
export interface View { limits: Limits; used: Record<string, Used>; money: number | null; next: Projection[] }

// Invented for the browser demo.
let saved: Limits = { all: 2_000_000, each: { gpt: 900_000 }, prices: {}, money: null };
const used: Record<string, Used> = { claude: { answers: 24, read: 610_000, written: 31_000 }, gpt: { answers: 31, read: 880_000, written: 26_000 } };
export const limitsView = command<{ conversation: string | null; targets: string[]; rounds: number; chars: number }, View>("limits_view", ({ targets }) => ({
  limits: saved, used, money: null,
  next: targets.map((agent) => (used[agent]
    ? { agent, local: false, from_answers: Math.min(10, used[agent].answers), read: Math.round(used[agent].read / used[agent].answers), written: Math.round(used[agent].written / used[agent].answers), money: null, over: saved.each[agent] && used[agent].read + used[agent].written >= saved.each[agent] ? `has used 906,000 tokens in 24 hours, and its limit is ${saved.each[agent]}` : null }
    : { agent, local: agent === "llama", from_answers: 0, read: null, written: null, money: null, over: null })),
}));
export const saveLimits = command<{ limits: Limits }, Limits>("limits_save", ({ limits }) => (saved = limits));
