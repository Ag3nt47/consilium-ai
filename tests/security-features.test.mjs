import assert from "node:assert/strict";
import { test } from "node:test";
import { counted, place, reading, size, tileState as reviewTile, verdict, what } from "../src/features/change-review/findings.mjs";
import { atWork, runs, stateOf, tileState as repairTile } from "../src/features/repair-loop/repairs.mjs";
import { outcome, summary, tileState as drillTile, verdict as drillVerdict } from "../src/features/defence-drills/drills.mjs";
import { checkedText, findingsText, grouped } from "../src/features/evidence-pack/packs.mjs";
import { protection, tileState as linkTile } from "../src/features/link-post-quantum/peers.mjs";

const finding = (severity, over = {}) => ({ severity, path: "a.py", line: 3, ...over });
const review = (over = {}) => ({ id: "r", project: "/p", what: "commit", commit: "0123456789ab", files: 1, added: 2, removed: 0, ts: 1, findings: [], problems: [], reading: null, ...over });

test("a review is called clean only when it was whole and found nothing", () => {
  assert.equal(verdict(review()).tone, "good");
  assert.deepEqual(verdict(review({ problems: ["x"] })), { tone: "warn", text: "Not whole" });
  assert.deepEqual(verdict(review({ findings: [finding("note"), finding("serious"), finding("serious")] })), { tone: "bad", text: "2 serious" });
  assert.deepEqual(verdict(review({ findings: [finding("warning")] })), { tone: "warn", text: "1 warning" });
  assert.deepEqual(counted([finding("note"), finding("serious")]).map((one) => one.id), ["serious", "note"]);
});

test("a finding and a review say where and what", () => {
  assert.equal(place(finding("note")), "a.py:3");
  assert.equal(place(finding("note", { line: 0 })), "a.py");
  assert.equal(what(review()), "Commit 01234567");
  assert.equal(size(review()), "1 file, 2 added, 0 taken out");
  assert.equal(size(review({ what: "whole", files: 2, added: 1 })), "2 files, 1 line");
});

test("a reading that was cut off is not shown as running", () => {
  const working = review({ reading: { state: "working", points: [] } });
  assert.equal(reading(working, ["r"]).tone, "busy");
  assert.match(reading(working, []).text, /cut off/);
  assert.equal(reading(review(), []), null);
  const points = [{ verdict: "confirmed" }, { verdict: "refuted" }];
  assert.equal(reading(review({ reading: { state: "done", points } }), []).text, "2 points, 1 confirmed by the blue reader.");
  assert.equal(reading(review({ reading: { state: "failed", points: [], why: "No plan left." } }), []).text, "No plan left.");
});

test("the tile counts the newest review of each project", () => {
  const old = review({ ts: 1, findings: [finding("serious")] });
  assert.equal(reviewTile([old, review({ ts: 2 })]), null);
  assert.deepEqual(reviewTile([old, review({ ts: 2, project: "/q" })]), { kind: "needs", text: "1 serious" });
});

test("a repair says where it stands, also one of a later version", () => {
  assert.equal(stateOf({ state: "gave_up" }).tone, "warn");
  assert.deepEqual(stateOf({ state: "paused" }), { tone: "plain", text: "paused" });
  assert.ok(atWork({ state: "fix" }) && !atWork({ state: "ready" }));
  assert.deepEqual(repairTile([{ state: "ready" }, { state: "merged" }]), { kind: "needs", text: "1 to look at" });
  assert.equal(repairTile([{ state: "ready" }, { state: "test" }]).kind, "working");
  const last = { passed: true };
  assert.deepEqual(runs({ steps: [{ passed: false }, { passed: null }, last] }), { count: 2, failed: 1, last });
});

test("an attempt that was not played never counts as held", () => {
  const attempts = [{ outcome: "held" }, { outcome: "not_played" }];
  assert.deepEqual(drillVerdict(attempts), { tone: "warn", text: "Not all played" });
  assert.equal(drillVerdict([]).tone, "warn");
  assert.equal(drillVerdict([{ outcome: "held" }]).tone, "good");
  assert.equal(drillVerdict([...attempts, { outcome: "through" }]).tone, "bad");
  assert.equal(outcome({ outcome: "something new" }).text, "Not played");
  assert.deepEqual(summary({ drills: [{ attempts }] }), { all: 2, held: 1, through: 0, unknown: 1 });
  assert.equal(drillTile([]), null);
  assert.equal(drillTile([{ drills: [{ attempts }] }]).kind, "needs");
});

test("a pack signed by a stranger is not called confirmed", () => {
  assert.equal(checkedText({ good: true, ours: true }).tone, "good");
  assert.equal(checkedText({ good: true, ours: false }).tone, "warn");
  assert.equal(checkedText({ good: false, ours: true }).tone, "bad");
  assert.equal(findingsText({ serious: 1, warning: 2 }), "1 serious, 2 warnings");
  assert.equal(findingsText({}), "No findings");
  assert.equal(grouped("aabbccdd"), "aabb ccdd");
});

test("an ordinary session is never called post-quantum", () => {
  assert.equal(protection({ connected: true, protected: true }, true).text, "Post-quantum");
  assert.equal(protection({ connected: false, protected: true }, true).tone, "off");
  assert.match(protection({ connected: true, protected: false }, true).note, /older version/);
  assert.doesNotMatch(protection({ connected: true, protected: false }, false).note, /older version/);
  assert.deepEqual(linkTile({ peers: [{ connected: true, protected: true }, { connected: true }, { connected: false }] }), { kind: "on", text: "1 of 2" });
  assert.equal(linkTile({ peers: [] }), null);
});
