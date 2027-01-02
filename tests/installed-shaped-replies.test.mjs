import test from "node:test";
import assert from "node:assert/strict";
import { checkInstalledShapes } from "../scripts/check-installed-shaped-replies.mjs";

const jsonl = rows => rows.map(row => JSON.stringify(row)).join("\n") + "\n";
const trace = [1, 2, 3, 4].map(n => ({
  n, model: "qwen2.5-coder-0.5b-instruct", stream: false,
  ...(n < 3 ? { shape: "json_schema", strict: true, required: ["answer", "beyond", "command", "tasks"] } : { shape: null }),
}));
const rows = [];
function add(sender, kind, text, extra = {}) {
  const seq = rows.length + 1;
  rows.push({ id: "e" + seq, conversation: "trial", seq, sender, kind, text, ...extra });
}
function turn(question, answer, filter = false) {
  add("human", "message", question, { to: ["qwen"] });
  const trigger = rows.at(-1).id;
  add("qwen", "seen", "", { seen: [trigger] });
  if (filter) add("consilium", "system", "Consilium left out a command from Qwen because you asked for an answer without commands.");
  add("qwen", "message", answer, { trigger });
}
turn("What is 4 plus 7? Only answer with the number. No command or task changes.", "11", true);
add("consilium", "system", "Startup check");
turn("Please confirm that the retry worked.", "The retry worked.");
turn("Please confirm the next reply is plain.", "The next reply is plain.");

test("three installed turns include a single correction and one plain retry", () => {
  assert.deepEqual(checkInstalledShapes(jsonl(rows), jsonl(trace)), { requests: 4, answers: [4, 8, 11] });
});

test("reject changes to shape, retry count, command suppression and reply ownership", () => {
  for (const [index, change] of [[0, { strict: false }], [1, { required: ["answer"] }], [3, { shape: "json_schema" }]]) {
    assert.throws(() => checkInstalledShapes(jsonl(rows), jsonl(trace.with(index, { ...trace[index], ...change }))));
  }
  assert.throws(() => checkInstalledShapes(jsonl(rows), jsonl(trace.slice(0, 3))));
  for (const [index, change] of [[2, { text: "different" }], [3, { text: "11\n4 + 7" }], [7, { trigger: "e1" }], [10, { conversation: "other" }]]) {
    assert.throws(() => checkInstalledShapes(jsonl(rows.with(index, { ...rows[index], ...change })), jsonl(trace)));
  }
  assert.throws(() => checkInstalledShapes(jsonl(rows).trimEnd(), jsonl(trace)));
});
