import assert from "node:assert/strict";
import test from "node:test";
import { doneText, freezeRows, howLong, inOrder } from "../src/features/terminal-watch/runs.mjs";
import { RUNGS, rungState, usedText } from "../src/features/isolation/words.mjs";

const run = (id, more = {}) => ({ id, conversation: "c", agent: "claude", what: "turn", started: id * 1000, ended: null, program: true, command: null, lines: [], ...more });

test("runs at work stand first and an empty finished run is left out", () => {
  const list = inOrder([run(1, { ended: 9000, lines: [{ n: 1, from: "out", text: "x" }] }), run(2), run(3), run(4, { ended: 5000 })]);
  assert.deepEqual(list.map((one) => one.id), [3, 2, 1]);
  assert.deepEqual([howLong(4200), howLong(61_000), howLong(3_900_000), howLong(-5)], ["4 s", "1 min", "1 h 5 min", "0 s"]);
});

test("the freeze controls offer only what can be done", () => {
  const rows = freezeRows([{ id: "claude", name: "Claude" }, { id: "gpt", name: "GPT" }, { id: "gemini", name: "Gemini" }], [run(1), run(2, { agent: "gemini", what: "box" })], ["gpt"]);
  assert.deepEqual(rows.map((row) => row.state), ["working", "off", "resting"]);
  assert.deepEqual(rows.map((row) => row.can), [{ interrupt: true, kill: true, restart: true }, { interrupt: false, kill: false, restart: true }, { interrupt: false, kill: true, restart: false }]);
});

test("what an action did is said as it was", () => {
  const done = { ended: 1, forced: 0, asked_again: 0, elsewhere: 0 };
  assert.equal(doneText("interrupt", done, "GPT"), "Interrupted GPT.");
  assert.match(doneText("kill", { ...done, forced: 2 }), /^Killed everything\. 2 programs had to be ended by force\.$/);
  assert.equal(doneText("interrupt", { ...done, ended: 0 }), "Nothing was running.");
  assert.match(doneText("kill", { ...done, ended: 0 }, "GPT"), /switched off here/);
  assert.match(doneText("restart", { ...done, asked_again: 0 }), /nobody was asked/);
  assert.match(doneText("restart", done), /Stopped background work/);
  assert.match(doneText("restart", { ...done, ended: 0 }), /Nobody was at work/);
});

const view = (used, states, floor = "copy") => ({ settings: { floor, network: false, image: "", emulate: false }, used, copies: [], images: [], copy_possible: true, rungs: RUNGS.map((rung, at) => ({ rung: rung.id, state: states[at], detail: "" })) });

test("the panel never names a wall that is not there", () => {
  const none = view(null, ["missing", "missing", "missing", "works"], "sandbox");
  assert.match(usedText(none, true), /do not run/);
  assert.equal(rungState(none.rungs[3], none, true).text, "Weaker than you accept");
  assert.match(usedText(view(null, ["untested", "missing", "works", "works"]), true), /Not tested yet/);
  const sandbox = view("sandbox", ["missing", "missing", "works", "works"]);
  assert.match(usedText(sandbox, true), /system sandbox/);
  assert.match(usedText(sandbox, false), /directly on this computer/);
  assert.deepEqual(sandbox.rungs.map((row) => rungState(row, sandbox, true).text), ["Not available", "Not available", "In use", "Works"]);
  assert.equal(rungState(sandbox.rungs[2], sandbox, false).text, "Works", "nothing is in use while it is off");
});

test("background work is not taken for an AI's answer", () => {
  const [row] = freezeRows([{ id: "claude", name: "Claude" }], [run(1, { what: "beside" })], []);
  assert.deepEqual([row.state, row.can.interrupt, row.can.restart], ["resting", false, false]);
});
