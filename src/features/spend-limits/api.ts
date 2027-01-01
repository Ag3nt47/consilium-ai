import { command } from "../backend";
import { amount } from "../measuring/figures.mjs";
import { costAt, showCost } from "./cost.mjs";

export interface Price { read: number; written: number }
export interface Limits { all: number | null; each: Record<string, number>; prices: Record<string, Price>; money: number | null }
export interface Used { answers: number; read: number; written: number }
export interface Projection { agent: string; local: boolean; from_answers: number; read: number | null; written: number | null; money: number | null; over: string | null }
export interface View { limits: Limits; used: Record<string, Used>; money: number | null; next: Projection[] }

// Invented for the browser demo.
let saved: Limits = { all: 2_000_000, each: { gpt: 900_000 }, prices: {}, money: null };
const used: Record<string, Used> = { claude: { answers: 24, read: 610_000, written: 31_000 }, gpt: { answers: 31, read: 880_000, written: 26_000 } };
export const limitsView = command<{ conversation: string | null; targets: string[]; rounds: number; chars: number }, View>("limits_view", ({ targets, chars, rounds }) => {
  const total = Object.values(used).reduce((sum, row) => sum + row.read + row.written, 0);
  const money = Object.keys(saved.prices).length
    ? Object.entries(used).reduce((sum, [id, row]) => sum + (costAt(row, saved.prices[id]) ?? 0), 0)
    : null;
  const next = targets.map((agent) => {
    const row = used[agent], price = saved.prices[agent];
    const local = agent === "llama";
    const tokens = row ? row.read + row.written : 0;
    let over = null;
    if (!local) {
      if (saved.each[agent] && tokens >= saved.each[agent]) over = `has used ${amount(tokens)} tokens in 24 hours, and its limit is ${amount(saved.each[agent])}`;
      else if (saved.all && total >= saved.all) over = "The shared token limit has been reached.";
      else if (price && saved.money && money !== null && money >= saved.money) over = `The money limit of ${showCost(saved.money)} has been reached.`;
    }
    if (!row) return { agent, local, from_answers: 0, read: null, written: null, money: null, over };
    const read = Math.floor(row.read / row.answers) + Math.floor(chars / 4);
    const written = Math.floor(row.written / row.answers);
    const cost = costAt({ read, written }, price);
    return { agent, local, from_answers: Math.min(10, row.answers), read, written, money: cost === null ? null : cost * Math.max(1, rounds), over };
  });
  return { limits: saved, used, money, next };
});
export const saveLimits = command<{ limits: Limits }, Limits>("limits_save", ({ limits }) => (saved = limits));
