// Offline verifier for the synthetic trial in docs/HANDOFF_TRIAL.md. The
// request captures stay on this machine. Never use a personal profile.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createReadStream, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [runtime, weights, folder, id, checkpoint, source, first, second, returned, final] = process.argv.slice(2);
if (!final || !/^[0-9a-f-]+$/i.test(id)) {
  throw new Error("Expected runtime, GGUF, conversations folder, chat ID, checkpoint and five requests. See HANDOFF_TRIAL.md.");
}
const read = file => readFileSync(file, "utf8");
const json = file => JSON.parse(read(file));
const events = read(join(folder, id + ".jsonl")).trim().split("\n").map(JSON.parse);
const board = json(join(folder, "network.tasks.json")).board;
const summary = read(checkpoint).trim().replace(/^# Consilium handoff\s+/, "");
const moves = events.filter(e => e.kind === "message" && /^TASK: hand #1 to @/m.test(e.text));
assert.deepEqual(moves.map(e => [e.sender, ...e.to]), [
  ["sender", "qwen"], ["qwen", "sender"], ["sender", "qwen"],
]);
const report = moves[0].text;
const lines = report.split("\n");
assert.ok(lines.includes("TASK: hand #1 to @qwen") && lines.includes("TASK: done #2"));
const receipts = events.filter(e => e.sender === "consilium" && e.kind === "system" && e.text.includes("handed #1"));
assert.equal(receipts.length, moves.length);
for (const [i, move] of moves.entries()) {
  const receipt = receipts[i];
  assert.ok(receipt.seq > move.seq && (!moves[i + 1] || receipt.seq < moves[i + 1].seq));
  assert.ok(receipt.text.toLowerCase().includes(move.sender + " handed #1"));
  assert.ok(receipt.text.toLowerCase().includes("to " + move.to[0]));
  if (move.sender === "sender") assert.ok(receipt.text.includes("held 1 task update"));
}
const work = board.tasks.find(t => t.id === 1);
const control = board.tasks.find(t => t.id === 2);
assert.equal(work.owner, "qwen");
assert.equal(work.status, "doing");
assert.equal(work.by, "sender");
assert.deepEqual([control.owner, control.by, control.status, control.updated], ["human", "human", "doing", 1]);

const fields = [
  "Status: #1 unfinished", "Files: src/rate.rs", "Artifacts: reports/cents-713.log",
  "Tests: rounds_half_up failed, expected 105 got 104", "Blocker: cent rounding",
  "Next: rerun cargo test rounds_half_up",
];
for (const field of fields) assert.ok(lines.includes(field), "Missing field in sender report.");
const compact = fields.join(" | ");
assert.ok(summary.startsWith("EARLIER CONVERSATION DIGEST"));
assert.ok(summary.split("\n").includes("- [Sender] " + compact));
const prompt = file => {
  const { messages } = json(file);
  assert.deepEqual(messages.map(m => m.role), ["system", "user"]);
  return messages.map(m => `<|im_start|>${m.role}\n${m.content}<|im_end|>\n`).join("") + "<|im_start|>assistant\n";
};
const binding = text => {
  const matches = Array.from(text.matchAll(/^Handoff binding #1: ([0-9a-f]{32})$/gm));
  assert.equal(matches.length, 1, "Expected a single reservation for task 1.");
  return matches[0][1];
};
const sender = prompt(source);
assert.ok(sender.includes("#1 [doing · Sender]"));
const requests = [prompt(first), prompt(second)];
assert.notEqual(requests[0], requests[1], "Pass two distinct turns.");
assert.equal(binding(requests[0]), binding(requests[1]));
const back = prompt(returned);
const last = prompt(final);
assert.equal(new Set([sender, requests[0], back, last].map(binding)).size, 4, "Each change of owner must renew the binding.");
assert.ok(back.includes("#1 [doing · Sender]") && back.includes(moves[1].text));
assert.ok(last.includes("#1 [doing · Qwen]") && last.includes(moves[2].text));
assert.equal(moves[2].text, [...fields, "TASK: hand #1 to @qwen", "TASK: done #2"].join("\n"));
for (const text of requests) {
  assert.ok(text.includes("#1 [doing · Qwen]") && text.includes(summary));
  assert.equal(text.split(compact).length, 2, "Expected exactly one compact handoff in the request.");
  assert.ok(!text.includes("Fixture run details follow.") && !text.includes("TASK: done #2"));
}

const hash = createHash("sha256");
for await (const part of createReadStream(weights)) hash.update(part);
assert.equal(hash.digest("hex"), "1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32");
const local = createRequire(resolve(runtime, "package.json"));
const { getLlama } = await import(pathToFileURL(local.resolve("node-llama-cpp")).href);
const llama = await getLlama({ gpu: false, build: "never", usePrebuiltBinaries: true, skipDownload: true, progressLogs: false });
const model = await llama.loadModel({ modelPath: resolve(weights), gpuLayers: 0 });
try {
  const count = text => {
    const tokens = model.tokenize(text, true);
    assert.ok(model.detokenize(tokens, true) === text, "Tokenization changed the supplied text.");
    return tokens.length;
  };
  const prefix = Array.from(report.trim().replace(/\s+/g, " ")).slice(0, 420).join("").trimEnd() + "…";
  assert.ok(fields.every(field => !prefix.includes(field)));
  for (const text of requests) {
    const actual = count(text);
    const full = count(text.replace(compact, () => report));
    const clipped = count(text.replace(compact, () => prefix));
    assert.ok(actual < full && actual < clipped);
    console.log(JSON.stringify({ actual, full, clipped, savedAgainstFull: full - actual, savedAgainstClip: clipped - actual }));
  }
} finally {
  await model.dispose();
  await llama.dispose();
}
