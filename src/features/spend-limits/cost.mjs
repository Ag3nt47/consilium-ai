import { amount, typedMoney, typedNumber } from "../measuring/figures.mjs";

function tokens(text, label) {
  const value = typedNumber(text);
  if (value !== null && !(value > 0)) throw new Error(`Use a positive whole number for ${label} or leave it empty.`);
  return value;
}

function money(text, label) {
  const value = typedMoney(text);
  if (value !== null && !(value >= 0 && value <= 1_000_000)) {
    throw new Error(`Use an amount from 0 to 1000000 for ${label}, with up to six decimal places.`);
  }
  return value;
}

/** Match the engine's checks before saving, including limits for AIs outside today's council. */
export function parseLimits(fields, nameOf) {
  const all = tokens(fields.all, "the shared token limit");
  const most = money(fields.money, "the money limit");
  if (most === 0) throw new Error("The money limit must be greater than zero. Leave it empty for no limit.");
  const each = Object.create(null), prices = Object.create(null);
  for (const id of new Set([...Object.keys(fields.each), ...Object.keys(fields.read), ...Object.keys(fields.written)])) {
    const name = nameOf(id);
    const limit = tokens(fields.each[id], `${name}'s token limit`);
    const read = money(fields.read[id], `${name}'s read price`);
    const written = money(fields.written[id], `${name}'s write price`);
    if ((read === null) !== (written === null)) throw new Error(`${name} needs both prices, or none.`);
    if (limit !== null) each[id] = limit;
    if (read !== null) prices[id] = { read, written };
  }
  if (most !== null && !Object.keys(prices).length) throw new Error("A limit in money needs a price for at least one AI.");
  return { all, money: most, each, prices };
}

const figures = new Intl.NumberFormat("en-GB", { minimumFractionDigits: 2, maximumFractionDigits: 6 });
export function showCost(value) {
  if (!Number.isFinite(value) || value < 0) return "Unknown";
  return value > 0 && value < 0.000001 ? "<0.000001" : figures.format(value);
}

/** Prices are per million tokens, in the currency the person chose. */
export function costAt(usage, price) {
  if (!price) return null;
  return (usage.read * price.read + usage.written * price.written) / 1_000_000;
}

function eligibleCloud(rows, enabled) {
  return rows.filter((row) => !row.local && !(enabled && row.over));
}

/** Compare the panel's one-reply-per-AI forecast with the saved shared cap, even without prices. */
export function sharedTokenWarning(rows, enabled, used, limit) {
  if (!enabled || limit === null || used >= limit) return "";
  const eligible = eligibleCloud(rows, enabled);
  const known = eligible.filter((row) => row.from_answers > 0 && Number.isFinite(row.read) && Number.isFinite(row.written));
  const tokens = known.reduce((sum, row) => sum + row.read + row.written, 0);
  const left = limit - used;
  if (tokens < left) return "";
  const coverage = known.length === eligible.length ? "" : ` Estimates cover ${known.length} of ${eligible.length} eligible cloud AIs.`;
  return `The next replies could reach the shared 24-hour limit. Estimated use is ${amount(tokens)} tokens with ${amount(left)} left.${coverage}`;
}

/** Keep the engine's estimates. A missing price or history is not a zero-cost reply. */
export function nextEstimate(rows, enabled) {
  const eligible = eligibleCloud(rows, enabled);
  const known = eligible.filter((row) => row.from_answers > 0 && Number.isFinite(row.money) && row.money >= 0);
  if (!eligible.length) return "";
  if (!known.length) return "No cost estimate yet. Each estimate needs saved prices and a previous answer with token counts.";
  const value = showCost(known.reduce((sum, row) => sum + row.money, 0));
  const coverage = known.length === eligible.length ? "total" : "subtotal";
  const who = eligible.length === 1 ? "one cloud AI" : `${known.length} of ${eligible.length} cloud AIs`;
  return `Estimated ${coverage} for ${who} at saved prices is ${value}.`;
}
