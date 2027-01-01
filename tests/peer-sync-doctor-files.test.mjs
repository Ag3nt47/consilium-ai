import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { lstatSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { inspectDurableState, startIfNeeded } from "../scripts/peer-sync-doctor.mjs";

const cli = fileURLToPath(new URL("../scripts/peer-sync-doctor.mjs", import.meta.url));

function profile(t) {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-files-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(path.join(dir, "link"));
  return dir;
}

test("a named pipe without a writer cannot freeze the sync doctor", { skip: process.platform === "win32" }, t => {
  const dir = profile(t);
  for (const name of ["link.json", "outbox.json", "mirrors.json", "inbox.jsonl"]) {
    const file = path.join(dir, "link", name);
    execFileSync("mkfifo", [file]);
    const run = spawnSync(process.execPath, [cli, "--data", dir, "--json"], { encoding: "utf8", timeout: 5_000 });
    assert.ifError(run.error);
    assert.equal(run.status, 1, name);
    const report = JSON.parse(run.stdout);
    assert.equal(report.problems.length, 1);
    assert.ok(report.problems[0].includes(name));
    assert.equal(report.stateReadFailed, true);
    assert.ok(lstatSync(file).isFIFO());
    rmSync(file);
    if (name === "link.json") writeFileSync(file, "{}");
  }
});

test("an unreadable inbox preserves queue diagnostics and prevents automatic launch", async t => {
  const dir = profile(t);
  const link = path.join(dir, "link");
  writeFileSync(path.join(link, "link.json"), JSON.stringify({ enabled: true, peers: [{ node_id: "pc" }] }));
  writeFileSync(path.join(link, "outbox.json"), JSON.stringify({ pc: [{ kind: "chat", id: "private-marker" }] }));
  const before = inspectDurableState(dir);
  mkdirSync(path.join(link, "inbox.jsonl"));
  const report = inspectDurableState(dir);
  assert.equal(before.stateReadFailed, false, "optional missing files are normal");
  assert.equal(report.queued, 1);
  assert.equal(report.inboxRecords, null);
  assert.equal(report.invalidInboxRecords, null);
  assert.equal(report.interruptedInboxTail, null);
  assert.match(report.problems.join(" "), /inbox\.jsonl/);
  assert.doesNotMatch(JSON.stringify(report), /private-marker/);

  const server = net.createServer();
  await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  const repair = await startIfNeeded(report, { port, platform: "win32", env: {} });
  assert.equal(repair.attempted, false);
  assert.match(repair.detail, /could not be read/);
});
