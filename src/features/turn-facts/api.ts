import { api } from "../../api";
import { command } from "../backend";
import type { Fact } from "./facts.mjs";

// Invented, and the same every time: a day of answers by the demo's own council.
let demo: Fact[] | null = null;
async function demoFacts(): Promise<Fact[]> {
  if (demo) return demo;
  const ids = (await api.agents()).filter((agent) => agent.member).slice(0, 4).map((agent) => agent.id), start = Date.now() - 86_000_000;
  demo = Array.from({ length: 46 }, (_, turn) => {
    const agent = ids[(turn * 7 + (turn % 5)) % ids.length], ts = start + turn * 1_800_000;
    return turn % 13 === 12
      ? { ts, kind: "stand_in", fields: { conversation: "demo", failed: ids[(ids.indexOf(agent) + 1) % ids.length], agent } }
      : { ts, kind: "answer", fields: { conversation: "demo", event: `demo-${turn}`, agent, local: false, chars: 400 + (turn * 137) % 1900, input_tokens: 2_000 + (turn * 911) % 6_000, output_tokens: 120 + (turn * 53) % 700 } };
  });
  return demo;
}

/** As many as the engine gives at once (`SHOWN` in turn_facts.rs). */
export const MOST_FACTS = 500;
/** The newest facts at or after `from` (milliseconds since 1970), oldest first, at most `MOST_FACTS`. */
export const recentFacts = command<{ from: number }, Fact[]>("turn_facts_recent", async ({ from }) => (await demoFacts()).filter((fact) => fact.ts >= from));
/** Deletes the whole log. */
export const clearFacts = command<object, void>("turn_facts_clear", () => { demo = []; });
