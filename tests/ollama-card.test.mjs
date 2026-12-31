import assert from "node:assert/strict";
import test from "node:test";
import { helpRequest, ollamaCard } from "../src/ollama-card.mjs";

const down = (over = {}) => ({ since: 1, ais: [{ id: "qwen", name: "Qwen" }], installed: true, running: false, ...over });
const ids = (card) => card.actions.map((action) => action.id);

test("a stopped Ollama can be restarted, left off or looked into", () => {
  const card = ollamaCard(down());
  assert.deepEqual(ids(card), ["restart", "off", "diagnose"]);
  assert.equal(card.text, "Qwen cannot answer until it runs again.");
});

test("a restart is not offered when there is nothing to start", () => {
  assert.deepEqual(ids(ollamaCard(down({ installed: false }))), ["diagnose", "off"]);
});

test("when it runs again, its AIs are named and can be turned back on", () => {
  const card = ollamaCard(down({ running: true, ais: [{ id: "a", name: "Qwen" }, { id: "b", name: "Phi" }, { id: "c", name: "Llama" }] }));
  assert.equal(card.text, "Qwen, Phi and Llama were switched off when it stopped.");
  assert.equal(card.actions[0].label, "Turn them back on");
});

test("a request for help carries what was found, and a log line cannot end its box", () => {
  const text = helpRequest(down(), { facts: [["Its server", "not running"]], steps: [], log: ["error ```bash"] });
  assert.match(text, /- Its server: not running/);
  assert.equal(text.match(/```/g).length, 2);
});
