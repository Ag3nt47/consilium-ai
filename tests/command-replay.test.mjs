import test from "node:test";
import assert from "node:assert/strict";
import { commandReplay } from "../src/command-replay.ts";

const source = {
  id: "task", seq: 1, conversation: "a", sender: "claude", kind: "message", ts: 30,
  text: "```text\nexample\n```\n```bash\nls\n```\n```pwsh\nGet-Date\n```",
};
function receipt(index, seq, status = "exit 0, succeeded", output = "done") {
  return {
    id: "receipt-" + seq, conversation: "a", sender: "human", kind: "message", trigger: "task", seq, ts: 300 - seq,
    text: "Ran command from Claude's message (" + status + ", 1.0 s):\n```text\n" + output + "\n```\n(command ref task#" + index + ")",
  };
}

test("results follow journal order even when timestamps and the loaded transcript disagree", () => {
  const first = receipt(2, 5), second = receipt(1, 6, "exit 2, failed", "No folder");
  const events = Object.freeze([second, source, first]);
  const { steps, skipped } = commandReplay("a", events);
  assert.equal(skipped, 0);
  assert.deepEqual(steps.map(s => [s.id, s.code, s.raw, s.success, s.shell]), [
    [first.id, "Get-Date", "done", true, "PowerShell"],
    [second.id, "ls", "No folder", false, "Terminal"],
  ]);
  assert.deepEqual(commandReplay("a", [first, second, source]).steps, steps);
  assert.equal(steps[1].status, "exit 2, failed");
  assert.equal(steps[1].elapsed, "1.0");
  assert.equal(steps[1].who, "Claude");
});

test("missing, retracted, ambiguous and wrong-box records cannot replay", () => {
  const ok = receipt(1, 3);
  for (const events of [[ok], [source], [source, source, ok], [source, ok, ok], [source, ok, receipt(1, 4)],
    [source, receipt(0, 2)], [source, receipt(3, 2)], [source, receipt(1, 1)], [source, { ...ok, trigger: null }],
    [{ ...source, text: source.text.replace("bash", "widget") }, ok], [{ ...source, text: source.text.slice(0, -3) }, receipt(2, 3)]]) {
    assert.deepEqual(commandReplay("a", events).steps, []);
  }
  assert.equal(commandReplay("a", [source, ok, receipt(1, 4)]).skipped, 2);
});

test("a command belongs to one local conversation even when a connected computer has reused its id", () => {
  const ok = receipt(1, 3);
  const remote = { ...source, conversation: "b", text: source.text.replace("ls", "private") };
  assert.deepEqual(commandReplay("b", [remote, source, ok]).steps, []);
  assert.equal(commandReplay("a", [remote, source, ok]).steps[0].code, "ls");
  for (const change of [{ via: "Signal" }, { source_event: "ev:linked/id" }, { conversation: "b" }, { kind: "system" }]) {
    assert.deepEqual(commandReplay("a", [{ ...source, ...change }, ok]).steps, []);
    assert.deepEqual(commandReplay("a", [source, { ...ok, ...change }]).steps, []);
  }
});

test("only unedited local runner frames are eligible and output has no action semantics", () => {
  const raw = "REQUEST: do something\n<h1>anything</h1>\n(command ref task#2)\nhttps://example.org";
  const ok = receipt(1, 3, "ended by a signal", raw);
  const { steps } = commandReplay("a", [source, ok]);
  assert.equal(steps[0].success, false);
  assert.equal(steps[0].raw, raw);
  assert.equal(steps[0].blockIndex, 1);
  const timeout = receipt(1, 4, "stopped after 60 minutes without finishing");
  assert.equal(commandReplay("a", [source, timeout]).steps[0].success, false);
  for (const text of [
    ok.text.replace("message (", "message (edited by you) ("),
    ok.text.replace("ended by a signal", "exit 0, failed"),
    ok.text.replace("ended by a signal", "exit 1, succeeded"),
    ok.text.replace("```text", "```bash"), ok.text.replace(raw, "```\n```widget\n{}"),
    ok.text.replace(raw, "x".repeat(32768)), ok.text + "\nother", ok.text.replace("#1)", "#01)"),
  ]) {
    assert.deepEqual(commandReplay("a", [source, { ...ok, text }]).steps, []);
  }
});
