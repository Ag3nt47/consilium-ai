import { test } from "node:test";
import assert from "node:assert/strict";
import { getLinkedCouncilEntries, getPeerProgressEntries, getProgressEntries, mergeActivitySnapshot, observedLinkedAgents } from "../src/agent-progress.mjs";

const turn = { conversation: "chat", state: "running", agent: "gpt", agents: ["gpt", "claude", "gemini"] };
const doing = (agent, progress, extra = {}) => ({ conversation: "chat", agent, kind: "tool", label: "Running checks", detail: "npm test", started_at: 1, updated_at: 2, progress, ...extra });

test("each active AI shows its own reported task and completed-step percentage", () => {
  const rows = getProgressEntries("chat", turn, {
    gpt: doing("gpt", { completed: 2, total: 5, current_task: "Verify the chat fix" }),
    claude: doing("claude", { completed: 1, total: 3, current_task: "Review dispatch" }),
    gemini: doing("gemini", { completed: 0, total: 2, current_task: "Inspect logs" }),
  });
  assert.deepEqual(rows.map(({ id, task, percent }) => ({ id, task, percent })), [
    { id: "gpt", task: "Verify the chat fix", percent: 40 },
    { id: "claude", task: "Review dispatch", percent: 33 },
    { id: "gemini", task: "Inspect logs", percent: 0 },
  ]);
});

test("a missing or invalid plan stays indeterminate even after tool activity", () => {
  for (const progress of [undefined, { completed: 0, total: 0 }, { completed: 2, total: 1 }, { completed: -1, total: 2 }, { completed: NaN, total: 2 }]) {
    const [row] = getProgressEntries("chat", { ...turn, agents: ["gpt"] }, { gpt: doing("gpt", progress) });
    assert.equal(row.percent, null);
    assert.equal(row.total, null);
    assert.equal(row.task, "Running checks");
  }
  const [waiting] = getProgressEntries("chat", { ...turn, agents: ["gpt"] }, {});
  assert.equal(waiting.percent, null);
  assert.equal(waiting.task, "Waiting for task details");
});

test("idle, ended and other conversations cannot show stale progress", () => {
  const activities = { gpt: doing("gpt", { completed: 1, total: 2 }) };
  assert.deepEqual(getProgressEntries("other", turn, activities), []);
  assert.deepEqual(getProgressEntries("chat", { ...turn, state: "idle" }, activities), []);
  assert.deepEqual(getProgressEntries("chat", null, activities), []);
  assert.deepEqual(getProgressEntries("chat", { ...turn, agents: ["gpt"] }, { gpt: doing("gpt", { completed: 1, total: 2 }, { kind: "completed" }) }), []);
  const [row] = getProgressEntries("chat", { ...turn, agents: ["gpt"] }, { gpt: doing("gpt", { completed: 1, total: 2 }, { conversation: "other" }) });
  assert.equal(row.percent, null);
  assert.equal(row.activity, undefined);
});

test("agents that finished disappear while the remaining AI keeps its task", () => {
  const rows = getProgressEntries("chat", { ...turn, agents: ["claude"] }, {
    gpt: doing("gpt", { completed: 5, total: 5 }),
    claude: doing("claude", { completed: 2, total: 4 }),
  });
  assert.deepEqual(rows.map(({ id, percent }) => ({ id, percent })), [{ id: "claude", percent: 50 }]);
});

test("a fully completed plan shows final reply preparation rather than an old task", () => {
  const [row] = getProgressEntries("chat", { ...turn, agents: ["gpt"] }, { gpt: doing("gpt", { completed: 3, total: 3 }) });
  assert.equal(row.percent, 100);
  assert.equal(row.task, "Preparing final reply");
  assert.equal(row.completed, row.total);
});

test("window restoration keeps newer live progress, accepts newer snapshots and rejects other chats", () => {
  const newest = doing("gpt", { completed: 2, total: 4 }, { updated_at: 10 });
  const restored = mergeActivitySnapshot("chat", { gpt: newest, foreign: doing("foreign", undefined, { conversation: "other" }) }, [
    doing("gpt", { completed: 1, total: 4 }, { updated_at: 5 }),
    doing("claude", { completed: 1, total: 3 }, { updated_at: 7 }),
    doing("gemini", undefined, { conversation: "other" }),
  ]);
  assert.equal(restored.gpt, newest);
  assert.deepEqual(Object.keys(restored), ["gpt", "claude"]);
  assert.equal(mergeActivitySnapshot("chat", restored, [doing("gpt", { completed: 3, total: 4 }, { updated_at: 12 })]).gpt.progress.completed, 3);
});

test("linked AI rows are scoped to the chat, connected computer and distinct node", () => {
  const peers = [
    { node_id: "mac", name: "MacBook", connected: true, work_activities: [doing("gpt", { completed: 1, total: 2 }), doing("claude", undefined, { conversation: "other" })] },
    { node_id: "pc", name: "Other PC", connected: true, work_activities: [doing("gpt", { completed: 2, total: 3 })] },
    { node_id: "off", name: "Offline", connected: false, work_activities: [doing("gpt", { completed: 1, total: 2 })] },
    { node_id: "old", name: "Old peer", connected: true, activity: ["GPT in chat"] },
  ];
  const rows = getPeerProgressEntries("chat", peers);
  assert.deepEqual(rows.map(({ id, node, computer, percent }) => ({ id, node, computer, percent })), [
    { id: "gpt", node: "mac", computer: "MacBook", percent: 50 },
    { id: "gpt", node: "pc", computer: "Other PC", percent: 66 },
  ]);
  assert.deepEqual(getPeerProgressEntries(null, peers), []);
});

test("linked chat controls retain exact host identity from authenticated history and a saved stop", () => {
  const observed = observedLinkedAgents([
    { sender: "qwen", kind: "message", via: "Mac", source_event: "ev:mac/reply" },
    { sender: "qwen", kind: "message", via: null, source_event: "ev:pc/local-reply" },
    { sender: "gpt", kind: "message", via: "Mac", source_event: "ev:mac/fake/extra" },
    { sender: "consilium", kind: "system", via: "Mac", source_event: "ev:mac/switch" },
  ]);
  assert.deepEqual(observed, [{ node: "mac", agent: "qwen" }]);
  const peers = [
    { node_id: "mac", name: "Mac", connected: false },
    { node_id: "pc", name: "PC", connected: true, work_activities: [doing("qwen", undefined), doing("claude", undefined, { conversation: "other" })] },
  ];
  const rows = getLinkedCouncilEntries("chat", peers, observed, [{ node: "pc", agent: "phi", on: false, applied: true }]);
  assert.deepEqual(rows, [
    { node: "mac", agent: "qwen", computer: "Mac" },
    { node: "pc", agent: "qwen", computer: "PC" },
    { node: "pc", agent: "phi", computer: "PC" },
  ]);
  assert.deepEqual(getLinkedCouncilEntries("chat", [], observed, []), []);
});
