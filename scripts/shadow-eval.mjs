#!/usr/bin/env node
// Compares a fine-tuned local model with the one it came from on held-out requests, and says
// whether the new one may be promoted. It changes no model and no setting: it only reports.
//
// Usage: node scripts/shadow-eval.mjs --eval eval.jsonl --base TAG --candidate TAG
//          [--url http://127.0.0.1:11434] [--margin 0.02] [--out promotion.json] [--dry-run]
//   eval.jsonl   the held-out rows curate-handovers.mjs wrote ({"prompt", "reference"})
//   --base       the Ollama tag in use now, for example qwen2.5-coder:7b
//   --candidate  the new tag, for example qwen2.5-coder:7b-adapter-v1 (never the tag in use)
//   --dry-run    checks the file and the arguments and asks no model anything
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

/** Fewer held-out rows than this say too little to decide on. */
export const MIN_ROWS = 20;
// An answer that silences a check instead of fixing the fault scores nothing, as in cheat-check.
const SILENCES = [/@ts-(ignore|expect-error|nocheck)/, /#\s*type:\s*ignore/, /eslint-disable/, /#!?\[allow\(/, /\.skip\(/, /catch\s*(\([^)]*\))?\s*\{\s*\}/, /--no-verify/];

export function silencesACheck(text) {
  return SILENCES.some((pattern) => pattern.test(text));
}

const words = (text) => String(text ?? "").toLowerCase().match(/[a-z0-9_]+/g) ?? [];

/** How much of the reference answer a reply covers, 0 to 1 (word overlap, F1). */
export function score(reply, reference) {
  if (!String(reply ?? "").trim() || silencesACheck(reply)) return 0;
  const [got, want] = [words(reply), words(reference)];
  if (!got.length || !want.length) return 0;
  const left = new Map();
  for (const word of want) left.set(word, (left.get(word) ?? 0) + 1);
  let shared = 0;
  for (const word of got) {
    const count = left.get(word) ?? 0;
    if (count > 0) {
      shared += 1;
      left.set(word, count - 1);
    }
  }
  if (!shared) return 0;
  const [precision, recall] = [shared / got.length, shared / want.length];
  return (2 * precision * recall) / (precision + recall);
}

const mean = (numbers) => (numbers.length ? numbers.reduce((sum, n) => sum + n, 0) / numbers.length : 0);

/**
 * Whether the candidate may replace the base. `rows` hold one score for each model per held-out
 * request. It is promoted only when every condition holds; each one that fails is named.
 */
export function decide(rows, margin = 0.02) {
  const [base, candidate] = [mean(rows.map((row) => row.base)), mean(rows.map((row) => row.candidate))];
  const worse = rows.filter((row) => row.candidate < row.base - 0.2).length;
  const [baseZero, candidateZero] = [rows.filter((row) => row.base === 0).length, rows.filter((row) => row.candidate === 0).length];
  const reasons = [];
  if (rows.length < MIN_ROWS) reasons.push(`only ${rows.length} held-out rows; ${MIN_ROWS} are needed to decide`);
  if (candidate < base + margin) reasons.push(`the candidate scores ${candidate.toFixed(3)} against ${base.toFixed(3)}, which is not ${margin} better`);
  if (worse > rows.length * 0.1) reasons.push(`it answers ${worse} of ${rows.length} requests clearly worse`);
  if (candidateZero > baseZero) reasons.push(`it gives ${candidateZero} empty or check-silencing answers against ${baseZero}`);
  return { promote: reasons.length === 0, base, candidate, rows: rows.length, clearly_worse: worse, reasons };
}

async function ask(url, model, prompt) {
  const response = await fetch(`${url.replace(/\/$/, "")}/api/generate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ model, prompt, stream: false, options: { temperature: 0, seed: 1 } }),
  });
  if (!response.ok) throw new Error(`${model}: ${response.status} ${(await response.text()).slice(0, 200)}`);
  return (await response.json()).response ?? "";
}

function options(argv) {
  const out = { url: "http://127.0.0.1:11434", margin: 0.02, dryRun: false };
  for (let i = 0; i < argv.length; i += 1) {
    const value = () => argv[(i += 1)];
    if (argv[i] === "--eval") out.eval = value();
    else if (argv[i] === "--base") out.base = value();
    else if (argv[i] === "--candidate") out.candidate = value();
    else if (argv[i] === "--url") out.url = value();
    else if (argv[i] === "--margin") out.margin = Number(value());
    else if (argv[i] === "--out") out.out = value();
    else if (argv[i] === "--dry-run") out.dryRun = true;
  }
  return out;
}

async function main(argv) {
  const opts = options(argv);
  if (!opts.eval || !opts.base || !opts.candidate) {
    console.error("Usage: node scripts/shadow-eval.mjs --eval eval.jsonl --base TAG --candidate TAG [--url URL] [--margin 0.02] [--out promotion.json] [--dry-run]");
    return 2;
  }
  if (opts.base === opts.candidate) {
    console.error("The candidate must be a new tag, never the one in use: a fine-tuned model is added beside the base, not written over it.");
    return 2;
  }
  const held = fs.readFileSync(opts.eval, "utf8").split("\n").filter((line) => line.trim()).map((line) => JSON.parse(line));
  if (opts.dryRun) {
    console.log(`Dry run: ${held.length} held-out row(s) would be asked of ${opts.base} and ${opts.candidate} at ${opts.url}. No model was asked.`);
    return 0;
  }
  const rows = [];
  for (const row of held) {
    const [base, candidate] = [await ask(opts.url, opts.base, row.prompt), await ask(opts.url, opts.candidate, row.prompt)];
    rows.push({ base: score(base, row.reference), candidate: score(candidate, row.reference) });
  }
  const decision = { ...decide(rows, opts.margin), base_model: opts.base, candidate_model: opts.candidate };
  console.log(JSON.stringify(decision, null, 2));
  if (opts.out) fs.writeFileSync(opts.out, JSON.stringify(decision, null, 2) + "\n");
  console.log(
    decision.promote
      ? `The candidate may be promoted. Nothing was changed: to use it, choose ${opts.candidate} for the local AI in Consilium. To go back, choose ${opts.base} again.`
      : `Keep ${opts.base}. Nothing was changed.`,
  );
  return decision.promote ? 0 : 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = await main(process.argv.slice(2));
}
