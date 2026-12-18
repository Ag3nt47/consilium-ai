import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { appendFileSync, mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { checkHumanChat } from "../scripts/check-human-chat.mjs";

const conversation = "11111111-1111-4111-8111-111111111111";
const script = fileURLToPath(new URL("../scripts/check-human-chat.mjs", import.meta.url));
function event(seq, sender, text, options = {}) {
  return { id: `event-${seq}`, seq, ts: seq * 1000, kind: "message", sender, text, ...options };
}
function fixture(t, events, taskIds = [], retracted = []) {
  const dataDir = mkdtempSync(join(tmpdir(), "consilium-chat-check-"));
  t.after(() => rmSync(dataDir, { recursive: true, force: true }));
  const dir = join(dataDir, "conversations");
  mkdirSync(dir);
  writeFileSync(join(dir, "network.tasks.json"), JSON.stringify({ board: { tasks: taskIds.map(id => ({ id })) } }));
  writeFileSync(join(dir, `${conversation}.retracted.json`), JSON.stringify(retracted));
  writeFileSync(join(dir, `${conversation}.jsonl`), events.map(row => JSON.stringify(row)).join("\n") + "\n");
  return { dataDir, conversation };
}

test("separate human follow-ups require their own scoped reply or recorded task", t => {
  const options = fixture(t, [
    event(1, "human", "Add the edit button"),
    event(2, "human", "Also fix its hover description", { via: "Signal" }),
    event(3, "gpt", "", { kind: "seen", seen: ["event-1", "event-2"] }),
    event(4, "gpt", "Changed the edit button", { seen: ["event-1"] }),
    event(5, "claude", "Unrelated progress report"),
    event(6, "human", "Also preserve my other setting"),
    event(7, "consilium", "Tasks: Claude added #8 Preserve settings. 0/1.", { kind: "system", seen: ["event-6"] }),
  ], [8]);
  const report = checkHumanChat(options);
  assert.equal(report.checked, 3);
  assert.equal(report.covered, 2);
  assert.deepEqual(report.open, [{
    conversation, seq: 2, id: "event-2", via: "Signal", status: "seen",
  }]);
});

test("failed replies, missing tasks and attachment-only requests need review", t => {
  const options = fixture(t, [
    event(1, "human", "Approved: Run command"),
    event(2, "human", "Ran command from ChatGPT (exit 0)"),
    event(3, "human", "I withdrew this"),
    event(4, "human", "", { attachments: [{ name: "request.txt" }] }),
    event(5, "gpt", "Provider error", { kind: "error", seen: ["event-4"] }),
    event(6, "human", "Track my caption"),
    event(7, "consilium", "Tasks: Claude added #99 Add a caption.", { kind: "system", seen: ["event-6"] }),
    event(8, "consilium", "A release note", { kind: "message", seen: ["event-6"] }),
  ], [], ["event-3"]);
  const report = checkHumanChat({ ...options, showText: true });
  assert.equal(report.checked, 2);
  assert.deepEqual(report.open.map(({ seq, status, text }) => [seq, status, text]), [
    [4, "reply failed", "(attachment)"],
    [6, "unanswered", "Track my caption"],
  ]);
});

test("one-shot check fails with pending messages and keeps private text out of its default report", t => {
  const options = fixture(t, [event(1, "human", "PRIVATE CHAT TEXT")]);
  const args = [script, "--data-dir", options.dataDir, "--conversation", conversation, "--json"];
  const pending = spawnSync(process.execPath, args, { encoding: "utf8" });
  assert.equal(pending.status, 1);
  assert.equal(JSON.parse(pending.stdout).open[0].seq, 1);
  assert.doesNotMatch(pending.stdout, /PRIVATE CHAT TEXT/);
  assert.equal(spawnSync(process.execPath, [...args, "--after", "1"]).status, 0);
  const profile = spawnSync(process.execPath, [script, "--conversation", conversation, "--json"], {
    encoding: "utf8", env: { ...process.env, CONSILIUM_DATA: options.dataDir },
  });
  assert.equal(profile.status, 1);
  assert.equal(JSON.parse(profile.stdout).open[0].seq, 1);
});

test("watch reports a new follow-up after the first message gets a reply", { timeout: 20_000 }, async t => {
  const options = fixture(t, [event(1, "human", "Earlier request")]);
  const child = spawn(process.execPath, [script, "--data-dir", options.dataDir, "--conversation",
    conversation, "--watch", "--interval", "1", "--json"], { stdio: ["ignore", "pipe", "inherit"] });
  t.after(() => child.kill());
  const lines = createInterface({ input: child.stdout });
  const reports = lines[Symbol.asyncIterator]();
  const first = JSON.parse((await reports.next()).value);
  assert.deepEqual(first.open.map(chat => chat.seq), [1]);
  const more = [
    event(2, "gpt", "Answered the earlier request", { seen: ["event-1"] }),
    event(3, "human", "Follow-up", { via: "Signal" }),
  ];
  const journal = join(options.dataDir, "conversations", `${conversation}.jsonl`);
  appendFileSync(journal, more.map(row => JSON.stringify(row)).join("\n") + "\n");
  const second = JSON.parse((await reports.next()).value);
  assert.equal(second.covered, 1);
  assert.deepEqual(second.open.map(chat => chat.seq), [3]);
  lines.close();
});
