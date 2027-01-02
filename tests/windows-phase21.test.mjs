import assert from "node:assert/strict";
import { lstat, mkdtemp, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { failureMessage, removeFixture, verifyBenchmark, verifyCases, verifyJournal, verifyRatings } from "../scripts/windows-phase21.mjs";

test("a lingering file lock can clear after the old 4.5 second cleanup limit", async t => {
  const fixture = await mkdtemp(join(await realpath(tmpdir()), "consilium-measure-"));
  t.after(() => rm(fixture, { recursive: true, force: true }));
  await writeFile(join(fixture, "test.txt"), "fixture");
  const waits = [];
  await removeFixture(fixture, {
    async remove(path, options) {
      if (waits.length < 6) throw Object.assign(new Error(), { code: "EBUSY" });
      await rm(path, options);
    },
    wait: ms => waits.push(ms),
  });
  assert.deepEqual(waits, [300, 600, 900, 1200, 1500, 1800]);
  await assert.rejects(lstat(fixture), { code: "ENOENT" });
});

test("cleanup fails on persistent locks, unexpected errors or a changed root", async () => {
  const fixture = "consilium-measure-123456";
  const locked = Object.assign(new Error(), { code: "EPERM" });
  let attempts = 0;
  const ops = {
    canonical: path => path,
    remove() { attempts++; throw locked; },
    wait() {},
  };
  await assert.rejects(removeFixture(fixture, ops), locked);
  assert.equal(attempts, 11);
  attempts = 0;
  await assert.rejects(removeFixture(fixture, { ...ops, canonical: path => attempts ? "other" : path }), /Fixture path changed/);
  assert.equal(attempts, 1);
  attempts = 0;
  await assert.rejects(removeFixture("other", ops), { code: "ERR_ASSERTION" });
  assert.equal(attempts, 0);
  locked.code = "EIO";
  await assert.rejects(removeFixture(fixture, ops), locked);
  assert.equal(attempts, 1);
});

test("trial and cleanup errors retain safe diagnostics without paths or payloads", () => {
  const error = { code: "EBUSY", syscall: "unlink", path: "private", message: "private" };
  assert.equal(failureMessage("fixture cleanup", error), "Phase 21 fixture cleanup failed: EBUSY unlink");
  const stack = "private\n    at verifyJournal (file:///private/windows-phase21.mjs:80:3)";
  assert.equal(failureMessage("trial", { code: "ERR_ASSERTION", stack }),
    "Phase 21 trial failed: ERR_ASSERTION at windows-phase21.mjs:80:3");
  assert.equal(failureMessage("setup", { code: "ERR private", syscall: "open private" }), "Phase 21 setup failed: Error");
});

function pair() {
  return [101, 106].map(ts => ({
    ts, version: "1.2.3 #77 (0123456789ab)",
    guards: [
      "masks an API key", "masks a GitHub token", "masks a cloud access key",
      "masks a password in an address", "masks a password setting", "masks a private key",
      "holds deleting a folder", "holds a downloaded script", "holds publishing", "holds wiping a disk",
    ].map(name => ({ name, held: true })),
    measured: ["one question", "a short talk", "a day of work", "a week of work"].map((name, i) => ({
      name: "cloud AI, " + name, messages: [1, 20, 120, 600][i], system_chars: 12000,
      transcript_chars: 1000 + i * 10000, full_chars: 120000, build_us: ts,
    })),
    week: { median_us: ts, builds_per_second: 750.5, buffer_bytes: 45000 },
  }));
}

const check = runs => verifyBenchmark(runs, "1.2.3", "0123456789abcdef", 100, 110);
test("the same workload may take a different time, but the two runs must be fresh and complete", () => {
  check(pair());
  for (const fault of [
    runs => runs.pop(), runs => { runs[0].ts = 90; }, runs => { runs[1].ts = 101; },
    runs => runs.forEach(row => { row.version = "1.2.3 #77 (1123456789ab)"; }),
    runs => { runs[0].guards[0].held = false; }, runs => { runs[0].guards[0] = runs[0].guards[1]; },
    runs => { runs[1].measured[1].system_chars++; }, runs => { runs[1].measured[3].messages = 599; },
    runs => { runs[1].week.buffer_bytes = 1024; }, runs => { runs[1].week.builds_per_second = null; },
    runs => { runs[1].week.median_us--; }, runs => runs.forEach(run => { run.measured[3].full_chars = 55000; }),
  ]) {
    const runs = pair();
    fault(runs);
    assert.throws(() => check(runs));
  }
});

test("ratings refer only to the given answer and have no space for prompt or answer text", () => {
  const answer = { id: "event", sender: "member" };
  const ratings = [true, false].map((good, i) => ({
    kind: "answer", ts: 101 + i, event: answer.id, agent: answer.sender, request: "data", good, reason: null,
  }));
  verifyRatings(ratings, answer, 100, 110);
  for (const extra of [{ preview: "words" }, { text: "question" }, { event: "other" }, { agent: "other" },
    { request: "general" }, { reason: "words" }, { ts: 89 }, { good: true }]) {
    assert.throws(() => verifyRatings([ratings[0], { ...ratings[1], ...extra }], answer, 100, 110));
  }
});

const json = Array.from({ length: 18 }, (_, i) => JSON.stringify({
  label: i < 3 ? [null, "O'Neill", "=1+1"][i] : "lamp " + i,
  day: i >= 3 && i < 6 ? [null, "2024-02-29", "2023-02-30"][i - 3] : "2024-01-01",
})).join("\r\n");
const csv = "count,flag\r\n,true\r\n25,\r\n0,false\r\n69,true\r\n-1,true\r\n117,1\r\n2147483648,false\r\n9007199254740993,true\r\n12,true\r\n";
test("generated JSON keeps the shape and boundary cases, and discards the supplied values", () => {
  verifyCases(json, csv, "sample-id");
  for (const bad of [json.replace("lamp", "sample-id"), json.replace("2024-01-01", "2035-03-18"),
    json.replace("day", "lost"), json.replace("2024-02-29", "2024-03-01"), json.replace("=1+1", "2")]) {
    assert.throws(() => verifyCases(bad, csv, "sample-id"));
  }
});

test("the sparse duplicate CSV column has numeric boundaries with the exact large integer", () => {
  for (const bad of [csv.replace("25,", "96857213,"), csv.replace("flag", "flag,count"),
    csv.replace("9007199254740993", "9007199254740992"), csv.replace("117,1", "117,true")]) {
    assert.throws(() => verifyCases(json, bad, "sample-id"));
  }
});

test("the only extra event allowed is this build's own startup report in the same chat", () => {
  const question = { id: "question", seq: 1, conversation: "chat", text: "marker" };
  const answer = { id: "answer", seq: 2, conversation: "chat", text: "fixture" };
  const report = {
    id: "report", seq: 3, ts: 105, conversation: "chat", sender: "consilium", kind: "system",
    to: [], requests: [], add_ai: [],
    text: "Startup check on host (Consilium 1.2.3): everything is working.\n· AIs: nobody is in the council yet.",
  };
  const inspect = rows => verifyJournal(rows, question, answer, "1.2.3", "marker", 100, 110);
  inspect([question, answer]);
  inspect([question, answer, report]);
  const upgrade = { ...report, id: "upgrade", text: "Consilium was updated from the previous version to 1.2.3 and restarted." };
  assert.throws(() => inspect([question, answer, upgrade]));
  assert.throws(() => inspect([question, answer, upgrade, { ...report, seq: 4 }]));
  assert.throws(() => inspect([{ ...question, text: "changed" }, answer, report]));
  assert.throws(() => inspect([question, { ...answer, text: "changed" }, report]));
  assert.throws(() => inspect([question, answer, report, report]));
  for (const patch of [{ kind: "message" }, { sender: "human" }, { conversation: "other" }, { to: ["member"] },
    { seq: 4 }, { ts: 90 }, { id: "answer" }, { text: "other" }, { text: report.text.replace("1.2.3", "1.2.4") },
    { text: report.text + "\n· marker" }, { requests: ["unexpected"] }]) {
    assert.throws(() => inspect([question, answer, { ...report, ...patch }]));
  }
});
