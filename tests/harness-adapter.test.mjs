import assert from "node:assert/strict";
import test from "node:test";
import {
  connectAgentToHarnesses,
  eligibleHarnessAgents,
  harnessPilotNote,
} from "../src/harness-adapter.mjs";

test("eligibleHarnessAgents includes cloud, local, non-member, switched-off, and red team AIs", () => {
  const agents = [
    { id: "red", name: "Red", local_model: true, red_team: true, member: false, available: false, local_power: "off" },
    { id: "qwen", name: "Qwen", local_model: true, member: false, available: false, local_power: "off" },
    { id: "grok", name: "Grok", local_model: false, member: false, available: true },
    { id: "offline-cloud", name: "Dead", local_model: false, member: false, available: false },
    { id: "phi", name: "Phi", local_model: true, member: true, available: true, local_power: "on" },
    { id: "gpt", name: "ChatGPT", local_model: false, member: true, available: true },
    { id: "claude", name: "Claude", local_model: false, member: true, available: true },
  ];

  const eligible = eligibleHarnessAgents(agents, {
    exhaustedIds: ["claude"],
    offHereIds: [],
  });

  assert.deepEqual(
    eligible.map((a) => a.id),
    ["gpt", "phi", "grok", "qwen", "red"],
  );
});

test("eligibleHarnessAgents excludes per-chat offHere AIs", () => {
  const agents = [
    { id: "gpt", name: "ChatGPT", local_model: false, member: true, available: true },
    { id: "qwen", name: "Qwen", local_model: true, member: true, available: false, local_power: "off" },
  ];
  assert.deepEqual(
    eligibleHarnessAgents(agents, { offHereIds: ["qwen"] }).map((a) => a.id),
    ["gpt"],
  );
});

test("connectAgentToHarnesses connects any cloud or local AI to all target harnesses without duplicates", () => {
  const superH = { kind: "builtin", id: "super", name: "SwitchBlade", agent: "" };
  const game = { kind: "preset", id: "game", name: "Game Development", agent: "gpt" };
  const artex = { kind: "reference", id: "reference:artex", name: "Artex", agent: "" };
  const custom = { kind: "custom", id: "custom:1", name: "Custom", instructions: "Do it.", agent: "claude" };

  const connected = connectAgentToHarnesses([superH, custom], [superH, game, artex], "qwen");
  assert.deepEqual(connected, [
    { ...superH, agent: "qwen" },
    custom,
    { ...game, agent: "qwen" },
    { ...artex, agent: "qwen" },
  ]);
});

test("harnessPilotNote describes automatic Council connection and local startup", () => {
  assert.equal(harnessPilotNote(undefined), "");
  assert.equal(harnessPilotNote({ id: "gpt", name: "ChatGPT", member: true, available: true }), "");
  assert.match(
    harnessPilotNote({ id: "qwen", name: "Qwen", local_model: true, member: false, local_power: "off" }),
    /not in the Council and is switched off/,
  );
  assert.match(
    harnessPilotNote({ id: "qwen", name: "Qwen", local_model: true, member: true, local_power: "off" }),
    /switched off/,
  );
  assert.match(
    harnessPilotNote({ id: "grok", name: "Grok", local_model: false, member: false, available: true }),
    /not in the Council yet/,
  );
});
