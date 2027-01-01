import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { checkLiveReply } from "../scripts/check-live-reply.mjs";

const digest = text => createHash("sha256").update(text).digest("hex");
const encode = rows => rows.map((row, i) => JSON.stringify({ conversation: "trial", seq: i + 1, ...row }) + "\n").join("");
const prefix = [
  { sender: "consilium", kind: "system", text: "Started" },
  { sender: "human", id: "question", to: ["qwen"], kind: "message", text: "Describe a leaf." },
  { sender: "qwen", kind: "seen", seen: ["question"], text: "" },
];
const reply = { sender: "qwen", kind: "message", trigger: "question", text: "A leaf reflects green light." };
const during = digest(encode(prefix));
const answer = digest(reply.text);
const journal = encode([...prefix, reply]);
const verify = (log = journal, snapshot = during, model = answer, first = "A leaf", second = "A leaf reflects") =>
  checkLiveReply(log, snapshot, model, first, second);

test("the trial ties the two displayed fragments to a single saved model answer", () => {
  assert.deepEqual(verify(), { question: 2, receipt: 3, answer: 4, characters: 28 });
});

test("the trial rejects a persisted draft, duplicate answer, or mismatched conversation or question", () => {
  for (const rows of [
    [...prefix, { ...reply, text: "A leaf" }, reply],
    [...prefix, reply, reply],
    [...prefix, { ...reply, conversation: "other" }],
    [...prefix, { ...reply, trigger: "other" }],
    [...prefix.slice(0, -1), { ...prefix.at(-1), text: "A leaf" }, reply],
    [...prefix.slice(0, -1), { ...prefix.at(-1), seen: "other-question" }, reply],
    [...prefix.slice(0, -1), { ...prefix.at(-1), seen: ["other"] }, reply],
  ]) {
    assert.throws(() => verify(encode(rows), digest(encode(rows.slice(0, -1)))), /fresh Qwen turn/);
  }
});

test("the trial rejects a rewritten journal, a changed answer and a partial journal write", () => {
  assert.throws(() => verify(journal.replace("Started", "Edited")), /history changed/);
  assert.throws(() => verify(journal.replace("green", "blue")), /model output/);
  assert.throws(() => verify(journal.trimEnd()), /finished journal/);
  assert.throws(() => verify("not JSON\n"), /Invalid journal record/);
});

test("the two observations must grow and both must precede the end of the answer", () => {
  for (const [first, second] of [
    ["", "A leaf"], ["A leaf", "A leaf"], ["A leaf", "A"], ["A", "A flower"], ["A", reply.text],
  ]) {
    assert.throws(() => verify(journal, during, answer, first, second), /unfinished prefixes/);
  }
});
