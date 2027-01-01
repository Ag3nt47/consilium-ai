import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { nightRecovered, workerRecovered } from "../scripts/checkpoint-recovery-trial.mjs";

function worker() {
  const before = {
    id: "job", conversation: "chat", folder: "copy", agent: "gpt", session: "same-session",
    status: "running", after_restart: true, access: "read",
    steps: [
      { text: "First", result: "one", tries: [{ at: 1, end: "done", warm: false }] },
      { text: "Second", result: null, tries: [{ at: 2, end: "working", warm: true }] },
    ],
  };
  const after = structuredClone(before);
  after.status = "done";
  after.steps[1].result = "two";
  after.steps[1].tries[0].end = "cut_off";
  after.steps[1].tries.push({ at: 3, end: "done", warm: true });
  const one = { role: "user", content: "STEP 1 OF 2, DO THIS NOW:\nFirst" };
  const two = { role: "user", content: "STEP 2 OF 2, DO THIS NOW:\nSecond" };
  const reply = { role: "assistant", content: "one" };
  const retry = { role: "user", content: "An earlier try at this step was cut off.\n" + two.content };
  return { before, after, requests: [[one], [one, reply, two], [one, reply, two, retry]], replies: ["one", "withheld", "two"] };
}

function night() {
  const before = {
    id: "job", conversation: "chat", mission: "mission", project: "original", copy: "copy",
    state: "working", tries: 0, base: "a".repeat(40), done_when: ["The color is reported."],
  };
  const checkpoint = {
    job: before.id, base: before.base, commit: "b".repeat(40), project: before.project, copy: before.copy,
    requirements: before.done_when, steps: ["Save cobalt draft"], uncommitted: ["second.txt"],
    changed: ["first.txt", "second.txt"], next: "Run git diff HEAD.",
  };
  const prompt = [
    "WHERE IT STANDS", "Started from commit aaaaaaaaaa; now at bbbbbbbbbb.",
    "Required:", "- The color is reported.", "Committed so far:", "- Save cobalt draft",
    "Changed, not committed:", "- second.txt", "Next: Run git diff HEAD.",
  ].join("\n");
  const events = [
    { seq: 1, conversation: "chat", id: "receipt", sender: "consilium", kind: "system", to: ["qwen"],
      text: "The night shift goes on with this job.\n\n" + prompt },
    { seq: 2, conversation: "chat", trigger: "receipt", sender: "qwen", kind: "message", text: "Received" },
  ];
  return { before, after: structuredClone(before), checkpoint, afterCheckpoint: structuredClone(checkpoint), prompt, events, answer: "Received" };
}

test("worker accepts one cold start and a warm retry of only the interrupted step", () => {
  assert.equal(workerRecovered(worker()), true);
  for (const alter of [
    x => x.after.steps[0].tries.push({ at: 4, end: "done", warm: true }),
    x => x.after.session = "other",
    x => x.after.steps[1].tries[0].end = "done",
    x => x.after.steps[1].result = "withheld",
    x => x.requests[2].splice(1, 1),
    x => x.requests.push(x.requests[0]),
    x => x.requests[2].at(-1).content = "An earlier try at this step was cut off.\n" + x.requests[0][0].content,
  ]) {
    const input = worker();
    alter(input);
    assert.equal(workerRecovered(input), false, String(alter));
  }
});

test("night recovery needs the same Git checkpoint, the actual prompt and one correlated answer", () => {
  assert.equal(nightRecovered(night()), true);
  for (const alter of [
    x => x.after.copy = "other",
    x => x.after.mission = "new",
    x => x.after.tries++,
    x => x.afterCheckpoint.commit = x.before.base,
    x => x.prompt = x.prompt.replace("second.txt", "third.txt"),
    x => x.prompt += "\n" + x.prompt,
    x => x.events[1].trigger = "older",
    x => x.events[1].conversation = "elsewhere",
    x => x.events.push(x.events[1]),
    x => x.answer = "different",
  ]) {
    const input = night();
    alter(input);
    assert.equal(nightRecovered(input), false, String(alter));
  }
});

test("a malformed or oversized capture fails without printing its contents", () => {
  const script = fileURLToPath(new URL("../scripts/checkpoint-recovery-trial.mjs", import.meta.url));
  for (const input of ["private-trial", JSON.stringify({ before: "private-trial" }),
    JSON.stringify({ ...worker(), extra: "private-trial".repeat(90_000) })]) {
    const result = spawnSync(process.execPath, [script, "worker"], { input, encoding: "utf8" });
    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.doesNotMatch(result.stderr, /private-trial/);
  }
});
