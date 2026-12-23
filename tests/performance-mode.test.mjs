import assert from "node:assert/strict";
import test from "node:test";
import { ECO_AFTER_MS, ECO_CLEAR_MS, INITIAL_PERFORMANCE, nextPerformance } from "../src/performance-mode.mjs";

const sample = (percent, hardware_profile = "performance") => ({
  percent,
  hardware_profile,
  adaptive_mode: percent >= 90 || hardware_profile === "conservative" ? "eco" : percent >= 70 || hardware_profile === "balanced" ? "balanced" : "full",
});

/** Feeds one sample every three seconds, as the app does, and returns every state. */
function run(percents, start = INITIAL_PERFORMANCE, profile = "performance") {
  const states = [];
  let state = start;
  percents.forEach((percent, index) => {
    state = nextPerformance(state, sample(percent, profile), index * 3_000);
    states.push(state);
  });
  return states;
}

test("a build that spikes past 90% for a few seconds at a time never reaches eco", () => {
  const states = run([91, 95, 60, 92, 97, 93, 88, 91, 94, 99, 72, 95]);
  assert.ok(states.every((state) => state.mode !== "eco" && !state.still));
});

test("eco begins only after the load has stayed high without a break", () => {
  const states = run(Array(10).fill(95));
  const first = states.findIndex((state) => state.mode === "eco");
  assert.equal(first * 3_000, Math.ceil(ECO_AFTER_MS / 3_000) * 3_000);
  assert.ok(states.slice(first).every((state) => state.mode === "eco"));
  assert.ok(states.every((state) => !state.still), "a busy healthy computer keeps its animations");
});

test("one calmer sample restarts the wait for eco", () => {
  const states = run([95, 95, 95, 95, 95, 95, 60, 95, 95, 95, 95, 95, 95]);
  assert.equal(states.findIndex((state) => state.mode === "eco"), -1);
});

test("eco ends only after the load has stayed clearly lower, not at the first dip", () => {
  const eco = { mode: "eco", still: false, since: null };
  assert.ok(run([85, 86, 84, 89, 85, 88, 82, 87], eco).every((state) => state.mode === "eco"), "85% is not clear of 90%");
  assert.ok(run([60, 95, 60, 95, 60, 95], eco).every((state) => state.mode === "eco"));
  const states = run(Array(8).fill(60), eco);
  const left = states.findIndex((state) => state.mode !== "eco");
  assert.equal(left * 3_000, Math.ceil(ECO_CLEAR_MS / 3_000) * 3_000);
  assert.equal(states[left].mode, "full");
});

test("conservative hardware is still and in eco from its first sample, and stays so", () => {
  const states = run([20, 30, 95, 20], INITIAL_PERFORMANCE, "conservative");
  assert.ok(states.every((state) => state.mode === "eco" && state.still));
});

test("balanced and full follow the sample at once: nothing visible depends on them", () => {
  assert.deepEqual(run([30, 75, 30]).map((state) => state.mode), ["full", "balanced", "full"]);
});

test("an unchanged answer returns the same object, so nothing re-renders for it", () => {
  const first = nextPerformance(INITIAL_PERFORMANCE, sample(30), 0);
  assert.equal(nextPerformance(first, sample(35), 3_000), first);
  assert.equal(nextPerformance(first, null, 6_000), first);
  const waiting = nextPerformance(first, sample(95), 9_000);
  assert.equal(nextPerformance(waiting, sample(96), 12_000), waiting);
});

import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");

test("the app acts on the steady answer, one step per sample", () => {
  const app = read("../src/App.tsx");
  assert.match(app, /setPressure\(p\);\s*setSteady\(\(state\) => nextPerformance\(state, p, Date\.now\(\)\)\);/);
  assert.match(app, /const adaptiveMode = steady\.mode;/);
  assert.match(app, /chatMotionEnabled\(prefs\.effects, steady\.still, reducedMotion\)/);
  assert.match(app, /dataset\.motion = steady\.still \? "still" : "live";/);
  assert.doesNotMatch(app, /pressure\?\.adaptive_mode/, "no feature follows a single sample");
});

test("only still hardware loses its animations; eco drops the costly polish and nothing else", () => {
  const styles = read("../src/styles.css");
  assert.match(styles, /\[data-motion="still"\] \*::after \{\s*animation: none !important;/);
  const eco = [...styles.matchAll(/\[data-performance="eco"\][^{]*\{([^}]*)\}/g)].map((match) => match[1]).join("\n");
  assert.ok(eco.includes("backdrop-filter: none"), "eco still drops the blur");
  assert.doesNotMatch(eco, /animation: none|transition-duration: 0\.01ms|transition: none/, "eco leaves motion alone");
  assert.doesNotMatch(styles, /:not\(\[data-performance="eco"\]\)/, "no expansion is switched off by a busy moment");
});
