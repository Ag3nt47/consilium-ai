import assert from "node:assert/strict";
import test from "node:test";
import { verifyBenchmark, verifyCases, verifyJournal, verifyRatings } from "../scripts/windows-phase21.mjs";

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
