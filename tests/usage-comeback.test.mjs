import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");

// Pull exhaustedUntil out of App.tsx and drop its type annotations so it runs here as plain JS.
const source = /function exhaustedUntil\([\s\S]*?\n\}\n/.exec(app)?.[0];
assert.ok(source, "exhaustedUntil is defined in App.tsx");
const exhaustedUntil = new Function(
  `${source.replace("(a: AgentInfo, now = Date.now()): number | null", "(a, now = Date.now())")}; return exhaustedUntil;`,
)();

const NOW = 1_000_000;
const usage = (remaining, windows) => ({ remaining_percent: remaining, windows, overall: null });

test("a benched AI is due back at its bench time", () => {
  assert.equal(exhaustedUntil({ available: true, benched_until: NOW + 60_000, usage: null }, NOW), NOW + 60_000);
});

test("an AI at 0% is due back when its last exhausted window resets", () => {
  const a = {
    available: true,
    usage: usage(0, [
      { label: "5-hour", remaining_percent: 0, resets_at: NOW + 1_000 },
      { label: "weekly", remaining_percent: 0, resets_at: NOW + 9_000 },
      { label: "other", remaining_percent: 40, resets_at: NOW + 500 },
    ]),
  };
  assert.equal(exhaustedUntil(a, NOW), NOW + 9_000);
});

test("the overall plan meter decides, not a single model's meter", () => {
  const a = {
    available: true,
    usage: {
      remaining_percent: 0,
      windows: [{ label: "model", remaining_percent: 0, resets_at: NOW + 1_000 }],
      overall: { remaining_percent: 0, windows: [{ label: "5-hour", remaining_percent: 0, resets_at: NOW + 7_000 }] },
    },
  };
  assert.equal(exhaustedUntil(a, NOW), NOW + 7_000);
  a.usage.overall.remaining_percent = 30;
  assert.equal(exhaustedUntil(a, NOW), null);
});

test("no timer for an AI with usage left or a reset already past", () => {
  assert.equal(exhaustedUntil({ available: true, usage: usage(50, []) }, NOW), null);
  assert.equal(exhaustedUntil({ available: true, usage: usage(0, [{ label: "w", remaining_percent: 0, resets_at: NOW - 1 }]) }, NOW), null);
});

test("the app re-reads the council when the soonest AI is due back", () => {
  assert.match(app, /const timer = window\.setTimeout\(\(\) => refreshAgents\(\), delay\);/);
  assert.match(app, /\}, \[comebackAt, refreshAgents\]\);/);
});
