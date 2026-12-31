import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { filesOf } from "../src/side-by-side.mjs";
import { folderText, hasChanges, jobActions, jobProof, jobStatus, minutesOf, overlapText, progress, removeQuestion, shiftButton, shiftText, timeText } from "../src/night-shift.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const settings = { on: false, from: 22 * 60, until: 7 * 60 };
const job = (state, more = {}) => ({ state, files: 1, tries: 0, review: null, checks: "`npm test` passed", copy: null, ...more });

test("times survive the time field, and nonsense is refused", () => {
  assert.equal(timeText(22 * 60 + 5), "22:05");
  assert.equal(minutesOf("07:30"), 450);
  assert.equal(minutesOf(timeText(1439)), 1439);
  for (const bad of ["", "24:00", "7", "12:60"]) assert.equal(minutesOf(bad), null);
});

test("work nobody reviewed is never shown as reviewed", () => {
  assert.match(jobProof(job("ready"), String), /not reviewed by a second AI/);
  assert.match(jobProof(job("ready", { review: { by: "gpt" } }), () => "ChatGPT"), /reviewed by ChatGPT/);
  assert.match(jobProof(job("ready", { who: ["claude", "qwen"] }), (id) => id.toUpperCase()), /changed by CLAUDE and QWEN;/);
  assert.equal(jobProof(job("set_aside"), String), "");
});

test("only finished work can be merged, and losing unmerged work is asked about", () => {
  assert.deepEqual(jobActions(job("ready")), ["merge", "remove"]);
  assert.deepEqual(jobActions(job("working")), []);
  assert.deepEqual(jobActions(job("set_aside")), ["retry", "remove"]);
  assert.match(removeQuestion(job("ready")), /not merged/);
  assert.match(removeQuestion(job("set_aside", { copy: "/x" })), /deleted/);
  assert.equal(removeQuestion(job("waiting")), null);
  assert.equal(jobStatus(job("set_aside", { files: 0 })).text, "Nothing to change");
});

test("the button speaks up only when there is something to say", () => {
  assert.equal(shiftButton(null), null);
  assert.equal(shiftButton({ running: false, jobs: [job("waiting"), job("merged")] }), null);
  assert.equal(shiftButton({ running: false, jobs: [job("ready"), job("ready")] }), "Night shift: 2 ready");
  assert.equal(shiftButton({ running: false, jobs: [job("ready"), job("needs_you")] }), "Night shift: 1 for you");
  assert.equal(shiftButton({ running: true, jobs: [] }), "Night shift: at work");
});

test("the top line says why it ended and what it needs to start", () => {
  assert.equal(shiftText({ settings, shift: null, running: false }), "Not set up to start by itself.");
  assert.match(shiftText({ settings: { ...settings, on: true }, shift: null, running: false }), /22:00, if Consilium is open and this computer is awake/);
  assert.match(shiftText({ settings, running: false, shift: { done: 2, set_aside: 1, why: "The night is over." } }), /2 done, 1 set aside\. The night is over\./);
});

test("getting better is claimed only with enough jobs to compare", () => {
  const over = (n, good) => Array.from({ length: n }, (_, i) => job(good ? "ready" : "set_aside", { ended: i + 1 }));
  assert.equal(progress(over(5, true)), null);
  assert.deepEqual(progress(over(6, true)), { now: 100, jobs: 6, before: null });
  const later = over(10, true).map((item) => ({ ...item, ended: item.ended + 100 }));
  assert.deepEqual(progress([...later, ...over(10, false)]), { now: 100, jobs: 10, before: 0 });
});

test("the night never pushes, and its commands are held to the stricter rule", () => {
  const copy = read("src-tauri/src/night_copy.rs");
  const shift = read("src-tauri/src/night_shift.rs");
  assert.doesNotMatch(copy + shift, /"push"|"publish"/);
  assert.match(copy, /"remote", "remove"/);
  assert.match(read("src-tauri/src/lib.rs"), /chat_auto_run_box_policy\(local \|\| night, false, false, block\)/);
  assert.match(read("src-tauri/src/lib.rs"), /if !local && !night && !mirror \{\s*mcp::run_unasked/);
});

test("every night command the window calls exists", () => {
  const lib = read("src-tauri/src/lib.rs");
  const called = [...read("src/api.ts").matchAll(/invoke<[^>]*(?:\[\])?>\("(night_[a-z_]+)"/g)].map((found) => found[1]);
  assert.equal(new Set(called).size, 8);
  for (const name of called) {
    assert.match(lib, new RegExp(`async fn ${name}\\(`));
    assert.match(lib, new RegExp(`^            ${name},$`, "m"));
  }
});

test("a Windows folder is shown the way people write it", () => {
  assert.equal(folderText("\\\\?\\C:\\work\\shop"), "C:\\work\\shop");
  assert.equal(folderText("\\\\?\\UNC\\server\\share"), "\\\\server\\share");
  assert.equal(folderText("/home/you/shop"), "/home/you/shop");
});

test("a patch becomes old and new lines beside each other", () => {
  const [changed, added, renamed, image, gone] = filesOf([
    "diff --git a/a b.js b/a b.js", "index 1..2 100644", "--- a/a b.js\t", "+++ b/a b.js\t", "@@ -10,4 +10,5 @@ function x()",
    " same", "-old one", "-old two", "+new one", "+new two", "+new three", " end", "\\ No newline at end of file",
    "diff --git a/n.txt b/n.txt", "new file mode 100644", "--- /dev/null", "+++ b/n.txt", "@@ -0,0 +1 @@", "+--- not a header",
    "diff --git a/x.txt b/y.txt", "similarity index 100%", "rename from x.txt", "rename to y.txt",
    "diff --git a/p.png b/p.png", "Binary files a/p.png and b/p.png differ",
    "diff --git a/z b/z", "deleted file mode 100644", "--- a/z", "+++ /dev/null", "@@ -1 +0,0 @@", "-++ b/looks like a header", "",
  ].join("\n"));
  assert.deepEqual([changed.path, changed.how, changed.added, changed.removed], ["a b.js", "changed", 3, 2]);
  assert.deepEqual(changed.rows, [
    { gap: "function x()" },
    { left: { n: 10, text: "same" }, right: { n: 10, text: "same" } },
    { left: { n: 11, text: "old one" }, right: { n: 11, text: "new one" } },
    { left: { n: 12, text: "old two" }, right: { n: 12, text: "new two" } },
    { left: null, right: { n: 13, text: "new three" } },
    { left: { n: 13, text: "end" }, right: { n: 14, text: "end" } },
  ]);
  assert.deepEqual([added.how, added.rows], ["added", [{ left: null, right: { n: 1, text: "--- not a header" } }]]);
  assert.deepEqual([renamed.path, renamed.from, renamed.how], ["y.txt", "x.txt", "renamed"]);
  assert.match(image.rows[0].gap, /Not text/);
  assert.deepEqual([gone.path, gone.how, gone.rows], ["z", "deleted", [{ left: { n: 1, text: "++ b/looks like a header" }, right: null }]]);
  assert.deepEqual(filesOf(""), []);
});

test("changes are offered only where they are kept", () => {
  assert.ok(hasChanges(job("ready")) && hasChanges(job("merged")) && hasChanges(job("set_aside", { copy: "/x" })));
  assert.ok(!hasChanges(job("set_aside")) && !hasChanges(job("waiting")) && !hasChanges(job("ready", { files: 0 })));
});

test("two finished jobs on the same files are named before one is merged", () => {
  assert.equal(overlapText({ title: "Search", files: ["a.js"] }), "Changes the same files as “Search”: a.js. Merge one, then run the project's checks before merging the other.");
  assert.match(overlapText({ title: "Search", files: ["a", "b", "c", "d", "e"] }), /: a, b, c and 2 more\./);
  assert.match(read("src/NightShift.tsx"), /view\.overlaps\[job\.id\]/);
});
