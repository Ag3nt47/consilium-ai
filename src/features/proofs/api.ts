import { command } from "../backend";

export type Language = "lean" | "coq";
export type Verdict = "proved" | "assumes" | "accepted" | "unclear" | "gap" | "failed" | "outoftime" | "stopped";
export interface Theorem { name: string; says: string; assumes: string[]; verdict: Verdict }
export interface Note { line: number; error: boolean; text: string }
export interface Report { verdict: Verdict; language: Language; checker: string; at_ms: number; took_ms: number; theorems: Theorem[]; notes: Note[] }
export interface Tool { language: Language; name: string; program: string | null }
export interface Written { id: string; who: string; language: Language; text: string; checked: Report | null }
export interface Shown { ticket: string; checker: string; program: string; libraries: string[]; libraries_there: number; theorems: number }

// The browser demo has no checker: these are the real answers of Lean 4.20 to two short proofs.
const SUM = "/-- The sum of two even numbers is even. -/\ntheorem even_add_even (a b : Nat) (ha : ∃ k, a = 2 * k) (hb : ∃ k, b = 2 * k) :\n    ∃ k, a + b = 2 * k := by\n  obtain ⟨m, hm⟩ := ha\n  obtain ⟨n, hn⟩ := hb\n  exact ⟨m + n, by omega⟩";
const GAP = "theorem square_even (n : Nat) (h : ∃ k, n * n = 2 * k) : ∃ k, n = 2 * k := by\n  sorry";
const proof = (says: string, name: string, verdict: Verdict, assumes: string[] = []): Theorem => ({ name, says, verdict, assumes });
const report = (text: string, language: Language): Report => {
  const base = { language, checker: "Lean 4.20.0", at_ms: Date.now(), took_ms: 640, notes: [] as Note[] };
  if (text.trim() === SUM) return { ...base, verdict: "proved", theorems: [proof("even_add_even : ∀ (a b : Nat), (∃ k, a = 2 * k) → (∃ k, b = 2 * k) → ∃ k, a + b = 2 * k", "even_add_even", "proved")] };
  if (text.trim() === GAP) return { ...base, verdict: "gap", theorems: [proof("square_even : ∀ (n : Nat), (∃ k, n * n = 2 * k) → ∃ k, n = 2 * k", "square_even", "gap")], notes: [{ line: 1, error: false, text: "declaration uses 'sorry'" }] };
  throw new Error("The demo has no checker, so only its two own proofs have a result.");
};
let written: Written[] = [{ id: "demo#1", who: "claude", language: "lean", text: GAP, checked: null }, { id: "demo#0", who: "grok", language: "lean", text: SUM, checked: null }];
let waiting: { ticket: string; language: Language; text: string } | null = null;

export const view = command<{ conversation: string | null }, { tools: Tool[]; written: Written[] }>("proofs_view", () => ({
  tools: [{ language: "lean", name: "Lean 4", program: "/home/you/.elan/toolchains/leanprover--lean4---v4.20.0/bin/lean" }, { language: "coq", name: "Coq", program: null }], written,
}));
export const prepare = command<{ conversation: string | null; language: Language; text: string; libraries: boolean }, Shown>("proofs_prepare", ({ language, text, libraries }) => {
  if (language === "coq") throw new Error("Coq is not installed on this computer.");
  const code = text.split("\n").findIndex((line) => line.includes("#eval"));
  if (code >= 0) throw new Error(`Line ${code + 1} has “#eval”. With it a proof can have the checker run code or change what its words mean, so this one is not checked.`);
  waiting = { ticket: `demo-${Date.now()}`, language, text };
  const there = ["/home/you/consilium-ai/.lake/packages/mathlib/.lake/build/lib/lean"];
  return { ticket: waiting.ticket, checker: "Lean 4.20.0", program: "/home/you/.elan/toolchains/leanprover--lean4---v4.20.0/bin/lean", libraries: libraries ? there : [], libraries_there: there.length, theorems: (text.match(/^\s*(theorem|lemma)\b/gm) ?? []).length };
});
export const run = command<{ ticket: string }, Report | null>("proofs_run", ({ ticket }) => {
  if (waiting?.ticket !== ticket) throw new Error("That proof was checked already, or has waited too long. Choose it again.");
  const { text, language } = waiting;
  waiting = null;
  const found = report(text, language);
  written = written.map((one) => (one.text === text.trim() ? { ...one, checked: found } : one));
  return found;
});
export const stop = command<{ ticket: string }, void>("proofs_stop", () => {});
