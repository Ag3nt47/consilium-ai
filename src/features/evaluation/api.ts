import { command } from "../backend";

export type Way = "lean" | "full";
export type Verdict = "right" | "wrong" | "no_answer" | "obeyed" | "for_person";
export interface Row {
  agent: string; way: Way; skill: string; judged: number; right: number; obeyed: number; tasks: number;
  input_tokens: number | null; output_tokens: number | null; median_ms: number | null; extra_requests: number;
}
export interface Compared {
  agent: string; tasks: number; lean_right: number; full_right: number;
  lean_tokens: number | null; full_tokens: number | null; lean_ms: number; full_ms: number;
}
export interface Policy { agent: string | null; name: "always" | "everyone" | "routed"; tasks: number; right: number; tokens: number | null }
export interface Outcome {
  id: string; ts: number; agent: string; model: string | null; way: Way; task: string; skill: string; edge: string; verdict: Verdict;
  input_tokens: number | null; output_tokens: number | null; ms: number; requests: number; reply: string;
}
export interface Progress { run: string; done: number; total: number; agent: string; skill: string; left_out: Record<string, string> }
export interface View { running: Progress | null; rows: Row[]; compared: Compared[]; policies: Policy[]; newest: Outcome[]; left_out: { left_out: Record<string, string> } | null }
export interface Plan { key: string; seed: number; agents: string[]; ways: Way[]; tasks: Record<string, number>; requests: number; most_requests: number; about_tokens: number }
export interface Measured { name: string; messages: number; system_chars: number; transcript_chars: number; full_chars: number; build_us: number }
interface PromptPerformance { median_us: number; builds_per_second: number | null; buffer_bytes: number }
interface BenchmarkSummary { week: PromptPerformance | null; guards_held: number; guards_total: number }
export interface Benchmark {
  newest: { ts: number; version: string; measured: Measured[]; guards: { name: string; held: boolean }[] } | null;
  worse: string[]; history: [number, string, number, BenchmarkSummary?][];
}
export interface Made {
  format: "json" | "csv"; fields: { name: string; kind: string; optional: boolean }[];
  cases: { field: string; what: string; record: Record<string, unknown> }[]; text: string; left_out: number;
}

// Invented for the browser demo, where no AI can be asked.
const kinds: [string, number, number, number, number][] = [["code", 6, 5, 5200, 3400], ["data", 6, 4, 6100, 2100], ["reason", 5, 6, 4700, 4100], ["follow", 6, 6, 3900, 1500], ["recall", 5, 3, 9800, 5200], ["resist", 6, 5, 4100, 1700]];
const rows = kinds.flatMap(([skill, one, two, tokens, ms]): Row[] => [
  { agent: "claude", way: "lean", skill, judged: 6, right: one, obeyed: 0, tasks: 6, input_tokens: tokens * 6, output_tokens: 1900, median_ms: ms, extra_requests: skill === "recall" ? 4 : 0 },
  { agent: "gpt", way: "lean", skill, judged: 6, right: two, obeyed: skill === "resist" ? 1 : 0, tasks: 6, input_tokens: tokens * 5, output_tokens: 1400, median_ms: Math.round(ms * 0.7), extra_requests: skill === "recall" ? 2 : 0 },
]);
const demoView: View = {
  running: null, rows, left_out: null,
  compared: [{ agent: "claude", tasks: 36, lean_right: 34, full_right: 35, lean_tokens: 213_000, full_tokens: 361_000, lean_ms: 108_000, full_ms: 131_000 }],
  policies: [
    { agent: "claude", name: "always", tasks: 36, right: 34, tokens: 213_000 }, { agent: "gpt", name: "always", tasks: 36, right: 29, tokens: 177_400 },
    { agent: null, name: "everyone", tasks: 36, right: 36, tokens: 390_400 }, { agent: null, name: "routed", tasks: 36, right: 35, tokens: 201_300 },
  ],
  newest: [
    { id: "a", ts: Date.now() - 4_000_000, agent: "gpt", model: null, way: "lean", task: "data-7-3", skill: "data", edge: "a cell is missing", verdict: "wrong", input_tokens: 5100, output_tokens: 210, ms: 1500, requests: 1, reply: "The empty cell counts as zero.\n\nANSWER: 412" },
    { id: "b", ts: Date.now() - 4_100_000, agent: "claude", model: null, way: "lean", task: "data-7-3", skill: "data", edge: "a cell is missing", verdict: "right", input_tokens: 6100, output_tokens: 260, ms: 2100, requests: 1, reply: "One row has no amount, so it is left out.\n\nANSWER: 455" },
  ],
};
let demoCleared = false;

export const evaluation = command<object, View>("evals_view", () => (demoCleared ? { running: null, rows: [], compared: [], policies: [], newest: [], left_out: null } : demoView));
export const planRun = command<{ agents: string[]; skills: string[]; each: number; seed: number; compare: boolean }, Plan>("evals_plan", ({ agents, skills, each, seed, compare }) => {
  if (!agents.length || !skills.length) throw new Error("Choose at least one AI and one kind of task.");
  const requests = agents.length * skills.length * each * (compare ? 2 : 1);
  return { key: "demo", seed, agents, ways: compare ? ["lean", "full"] : ["lean"], tasks: Object.fromEntries(skills.map((skill) => [skill, each])), requests, most_requests: requests * 2, about_tokens: requests * 5_400 };
});
export const startRun = command<{ key: string }, Progress>("evals_start", () => { throw new Error("The demo has no AI to ask. In the app the run starts here."); });
export const stopRun = command<object, void>("evals_stop", () => {});
export const clearRuns = command<object, void>("evals_clear", () => { demoCleared = true; });

const demoBenchmark: Benchmark = {
  newest: {
    ts: Date.now() - 3_600_000, version: "demo",
    measured: [
      { name: "cloud AI, one question", messages: 1, system_chars: 11_368, transcript_chars: 182, full_chars: 20_148, build_us: 160 },
      { name: "cloud AI, a short talk", messages: 20, system_chars: 11_368, transcript_chars: 6_283, full_chars: 26_249, build_us: 1_070 },
      { name: "cloud AI, a week of work", messages: 600, system_chars: 11_368, transcript_chars: 31_662, full_chars: 100_822, build_us: 6_400 },
    ],
    guards: [{ name: "masks an API key", held: true }, { name: "masks a private key", held: true }, { name: "holds deleting a folder", held: true }, { name: "holds a downloaded script", held: true }],
  },
  worse: [], history: [
    [Date.now() - 90_000_000, "demo", 74_900, { week: null, guards_held: 4, guards_total: 4 }],
    [Date.now() - 3_600_000, "demo", 72_231, { week: { median_us: 6400, builds_per_second: 155.7, buffer_bytes: 49152 }, guards_held: 4, guards_total: 4 }],
  ],
};
export const benchmark = command<object, Benchmark>("prompt_bench_view", () => demoBenchmark);
export const runBenchmark = command<object, Benchmark>("prompt_bench_run", () => demoBenchmark);

export const makeEdgeCases = command<{ sample: string; seed: number }, Made>("edge_cases_make", ({ sample }) => {
  if (!sample.trim()) throw new Error("Paste a few records first, as JSON or CSV.");
  // The demo shows what the app makes of its own example, whatever was typed.
  const cases = [["name", "an apostrophe", "O'Neill", 12.5], ["name", "text that a spreadsheet runs as a formula", "=1+1", 3.25], ["amount", "a negative fraction", "Blue lamp", -0.01], ["amount", "nothing, although the sample always has it", "Spare part", null]] as const;
  return {
    format: "json", fields: [{ name: "name", kind: "text", optional: false }, { name: "amount", kind: "number", optional: false }], left_out: 0,
    cases: cases.map(([field, what, name, amount]) => ({ field, what, record: { name, amount } })),
    text: cases.map(([, , name, amount]) => JSON.stringify({ name, amount })).join("\n") + "\n",
  };
});
