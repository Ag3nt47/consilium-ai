import assert from "node:assert/strict";
import test from "node:test";
import {
  agentReadyRefreshDelay,
  MAX_WAIT_MS,
  nextAgentReadyAt,
  RESET_GRACE_MS,
} from "../src/usage-ready-refresh.mjs";

const window = (remaining_percent, resets_at, label = "5-hour limit") => ({ label, remaining_percent, resets_at });

test("returns the first time an exhausted agent can rejoin", () => {
  const agents = [
    { id: "gpt", benched_until: 4_000, usage: null },
    { id: "claude", benched_until: 2_000, usage: null },
  ];
  assert.equal(nextAgentReadyAt(agents), 2_000);
});

test("waits for every exhausted plan window for one agent", () => {
  const agents = [{
    id: "claude",
    usage: {
      remaining_percent: 0,
      windows: [window(0, 2_000), window(0, 5_000, "weekly limit"), window(40, 1_000, "other")],
    },
  }];
  assert.equal(nextAgentReadyAt(agents), 5_000);
});

test("uses whole-plan availability instead of an exhausted model limit", () => {
  const agents = [{
    id: "gpt",
    usage: {
      remaining_percent: 0,
      windows: [window(0, 2_000)],
      model: { remaining_percent: 0, windows: [window(0, 2_000)] },
      overall: { remaining_percent: 70, windows: [window(70, 5_000, "weekly limit")] },
    },
  }];
  assert.equal(nextAgentReadyAt(agents), null);
});

test("keeps an elapsed reset so the app refreshes immediately after launch or wake", () => {
  const agents = [{ id: "gemini", benched_until: 900, usage: null }];
  assert.equal(nextAgentReadyAt(agents), 900);
  assert.equal(agentReadyRefreshDelay(900, 1_000), RESET_GRACE_MS);
});

test("schedules the refresh just beyond a future reset boundary", () => {
  assert.equal(agentReadyRefreshDelay(2_000, 1_000), 1_000 + RESET_GRACE_MS);
});

test("caps long waits so the timer can re-arm after sleep", () => {
  assert.equal(agentReadyRefreshDelay(MAX_WAIT_MS * 10, 0), MAX_WAIT_MS);
});

test("returns null when no AI is exhausted", () => {
  assert.equal(nextAgentReadyAt([
    { id: "gpt", usage: { remaining_percent: 45, windows: [window(45, 2_000)] } },
    { id: "claude", usage: null },
  ]), null);
});

test("ignores exhausted AIs that are not council members", () => {
  assert.equal(nextAgentReadyAt([
    { id: "claude", member: false, benched_until: 2_000, usage: null },
  ]), null);
});

test("can skip an overdue AI so a later AI's reset is still found", () => {
  const agents = [
    { benched_until: 1_000, usage: null },
    { benched_until: 9_000, usage: null },
  ];
  assert.equal(nextAgentReadyAt(agents), 1_000);
  assert.equal(nextAgentReadyAt(agents, 5_000), 9_000);
  assert.equal(nextAgentReadyAt(agents, 9_000), null);
});
