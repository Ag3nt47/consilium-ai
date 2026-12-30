import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { diffLines, limits, outcome, reportText, size } from "../src/features/rehearsal/rehearsal.mjs";

const pass = { ok: true, code: 0, output: "", took_ms: 1 }, fail = { ok: false, code: 2, output: "boom", took_ms: 1 };
const file = { path: "a.txt", kind: "changed", more: 1, less: 1, diff: "@@ -1 +1 @@\n-```\n+b\n" };
const report = { code: "make it", check: "make test", change: pass, before: pass, after: pass, files: [file], ignored: 0, beyond: 0, outside: [], links_made: 0, history: true, links: 0, copied: 3, applied: false };

test("a rehearsal is only called good when a check was there and passes after the change", () => {
  const tone = (more) => outcome({ ...report, ...more }).tone;
  assert.equal(tone({}), "good");
  assert.equal(tone({ before: fail }), "good");
  assert.equal(tone({ after: fail }), "bad");
  assert.equal(tone({ before: fail, after: fail }), "warn");
  assert.equal(tone({ before: null, after: null }), "info");
  assert.equal(tone({ change: fail }), "bad");
  assert.equal(tone({ outside: ["src/x"] }), "bad", "a command that reached the real project is never called good");
  assert.match(outcome({ ...report, after: { ...fail, code: null } }).text, /did not end/);
});

test("the message quotes the command and the differences and opens no command box", () => {
  const text = reportText({ ...report, change: fail });
  assert.match(text, /^I rehearsed this on a copy of the project: The change failed\./);
  assert.match(text, /```text\nmake it\n```/);
  assert.match(text, /a\.txt \(changed, \+1 -1\)/);
  assert.match(text, /````text\n@@ -1 \+1 @@\n-```\n\+b\n````/, "a difference that holds a fence stays inside its own");
  assert.match(text, /boom/);
  assert.doesNotMatch(text, /```(?:bash|sh|powershell|diff)/);
  assert.ok(reportText({ ...report, files: Array.from({ length: 50 }, (_, at) => ({ ...file, path: `${at}.txt`, diff: "@@\n+x".repeat(200) })) }).length < 8_000);
});

test("what the copy did not have is said, and sizes read as people write them", () => {
  assert.equal(limits(report), "The copy had 3 files and the Git history.");
  assert.match(limits({ ...report, history: false, links: 1, ignored: 2, beyond: 1 }), /no Git history\. 1 link was left out\. 2 files or folders that Git ignores were made too\. 1 more changed file is not listed\./);
  assert.match(limits({ ...report, links_made: 2 }), /The change made 2 links, which cannot be taken over from here\./);
  assert.deepEqual([size(10), size(2_500_000), size(3_200_000_000)], ["1 KB", "2.5 MB", "3.20 GB"]);
  assert.deepEqual(diffLines(file.diff).map((line) => line.kind), ["place", "less", "more"]);
});

test("nothing runs before the person's yes in the system's own dialog, and the copy has no remote", () => {
  const rust = readFileSync(new URL("../src-tauri/src/rehearsal.rs", import.meta.url), "utf8");
  const run = rust.slice(rust.indexOf("pub async fn rehearsal_run("), rust.indexOf("pub async fn rehearsal_stop("));
  assert.ok(run.indexOf("confirm_pages(") > 0 && run.indexOf("confirm_pages(") < run.indexOf("rehearse(&home"));
  const over = rust.slice(rust.indexOf("pub async fn rehearsal_take_over("), rust.indexOf("pub async fn rehearsal_forget("));
  assert.ok(over.indexOf("confirm_pages(") > 0 && over.indexOf("confirm_pages(") < over.indexOf("take_over(&data"));
  for (const part of [run, over]) assert.match(part, /is_on\(&engine\.data, SWITCH\)/, "switched off, neither does anything");
  assert.match(rust, /"remote", "remove", "origin"/);
});
