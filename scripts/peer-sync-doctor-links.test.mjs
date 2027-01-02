import assert from "node:assert/strict";
import { lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { inspectDurableState } from "./peer-sync-doctor.mjs";

function profile(t) {
  const dir = mkdtempSync(join(tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "link"));
  writeFileSync(join(dir, "link", "link.json"), '{"enabled":true,"peers":[{"node_id":"pc"}]}');
  return dir;
}

// Each target is valid if the doctor follows the link. Only genuine absence
// of the optional path can stand in for an empty file during repair.
for (const [name, contents, field, expected] of [
  ["outbox.json", '{"pc":[]}', "invalidOutbox", true],
  ["inbox.jsonl", '{"id":"private-marker"}\n', "inboxRecords", null],
  ["mirrors.json", '{"filed":[]}', "pendingFilingMarkers", null],
  ["mirrors.journal.jsonl", '{"journal":1,"generation":"active"}\n', "pendingFilingMarkers", null],
]) {
  test(name + " symlinks block repair with a missing or readable target", t => {
    const dir = profile(t);
    if (name === "mirrors.journal.jsonl") {
      writeFileSync(join(dir, "link", "mirrors.json"), '{"journal":"active"}');
    }
    const absent = inspectDurableState(dir);
    assert.equal(absent.stateReadFailed, false);
    assert.deepEqual(absent.problems, []);

    const file = join(dir, "link", name);
    const target = join(dir, "private-marker");
    symlinkSync(target, file, "file");
    for (const readable of [false, true]) {
      if (readable) writeFileSync(target, contents);
      const report = inspectDurableState(dir);
      assert.equal(report.stateReadFailed, true);
      assert.equal(report[field], expected);
      assert.equal(report.problems.length, 1);
      assert.ok(report.problems[0].includes(name));
      assert.doesNotMatch(JSON.stringify(report), /private-marker/);
      assert.ok(lstatSync(file).isSymbolicLink());
    }
    assert.equal(readFileSync(target, "utf8"), contents);
  });
}

test("a dangling diagnostic log produces only a warning", t => {
  const dir = profile(t);
  symlinkSync(join(dir, "private-marker"), join(dir, "stall.log"), "file");
  const report = inspectDurableState(dir);
  assert.equal(report.stateReadFailed, false);
  assert.deepEqual(report.problems, []);
  assert.match(report.warnings.join(" "), /Could not check.*stall\.log/);
  assert.doesNotMatch(JSON.stringify(report), /private-marker/);
});
