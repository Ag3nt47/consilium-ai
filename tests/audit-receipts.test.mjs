import assert from "node:assert/strict";
import test from "node:test";
import { createAuditReceipt, compareAuditReceipt, MAX_RECEIPT_CHARS } from "../src/audit-receipts.mjs";

const here = events => ({ local: "workstation", peer: "laptop", conversation: "original", events });
const there = events => ({ local: "laptop", peer: "workstation", conversation: "mirror", events });
const message = (seq, text, extra = {}) => ({
  id: `event-${seq}`, seq, sender: "human", kind: "message", text, conversation: "original", ...extra,
});
const received = event => ({
  ...event, id: `different-id-${event.seq}`, seq: 100 + event.seq, conversation: "mirror",
  via: "Other", source_event: `ev:workstation/${event.id}`,
});

test("a receipt compares the selected source by original identity across mirror IDs, order and gaps", async () => {
  const events = [
    message(1, "A chat message"),
    message(2, "REQUEST: Share my private draft", { sender: "assistant" }),
    message(3, "Approved: one change"),
    message(4, "Denied: next change"),
    message(5, "ADD_AI: gemini", { sender: "assistant" }),
    message(6, "Local system error", { kind: "error" }),
    message(7, "REQUEST: other chat", { conversation: "not-this-chat" }),
    message(8, "REQUEST: another origin", { source_event: "ev:tablet/other", via: "Tablet" }),
    message(9, "Approved: only there"),
  ];
  const remote = there([
    ...[events[8], events[4], events[1], events[0]].map(received),
    { ...received(events[2]), text: "Denied: one change" },
    { ...received(events[6]), conversation: "elsewhere" },
    { ...received(events[7]), source_event: "ev:tablet/other" },
    { ...received(events[3]), via: null },
    message(10, "REQUEST: local private message", { conversation: "mirror" }),
  ]);
  const before = structuredClone(remote);
  const receipt = await createAuditReceipt(remote);
  assert.deepEqual(remote, before);
  assert.equal(JSON.parse(receipt).rows.length, 5);
  assert.doesNotMatch(receipt, /laptop|workstation|mirror|event-|human|assistant|REQUEST|private|draft|Approved|Denied/);
  assert.notEqual(receipt, await createAuditReceipt(remote), "each export gets fresh fingerprints");
  const local = here(events.slice(0, 8));
  const report = { matching: 2, changed: [3], missing: [4], proofIds: 0, onlyThere: 1 };
  assert.deepEqual(await compareAuditReceipt(local, receipt), report);
  assert.deepEqual(await compareAuditReceipt(local, receipt), report, "comparing again is inert");
});

test("ordinary messages establish overlap but are never counted as audit findings", async () => {
  const anchor = message(1, "Project discussion");
  const receipt = await createAuditReceipt(there([received(anchor)]));
  const report = await compareAuditReceipt(here([anchor, message(2, "Approved: waiting")]), receipt);
  assert.deepEqual(report, { matching: 0, changed: [], missing: [2], proofIds: 0, onlyThere: 0 });
  const modified = await compareAuditReceipt(here([{ ...anchor, text: "REQUEST: later edit" }]), receipt);
  assert.deepEqual(modified.changed, [1]);
});

test("rewritten notes compare only proof IDs and types, never the approval or its text", async () => {
  const system = { kind: "system", sender: "consilium" };
  const review = '{"completed":true,"action":"deny","quote":"private"}';
  const events = [
    message(1, "Auto-continue: auto-approved because Auto-run this chat is on\nAuto-approval request refs: []", system),
    message(2, "Cloud review outcome: " + review, system),
    message(3, "Unrelated local note", system),
  ];
  const imported = [
    { ...received(events[0]), text: "Auto-continue: the peer auto-approved 1 ordinary request(s)\nPeer auto-approval request refs: []" },
    { ...received(events[1]), text: "Peer cloud review outcome: " + review },
    received(events[2]),
  ];
  const receipt = await createAuditReceipt(there(imported));
  assert.equal(JSON.parse(receipt).rows.length, 2);
  assert.doesNotMatch(receipt, /private|deny|approval/);
  assert.deepEqual(await compareAuditReceipt(here(events), receipt),
    { matching: 0, changed: [], missing: [], proofIds: 2, onlyThere: 0 });
});

test("wrong peers, wrong direction, unrelated chats and malformed snapshots fail closed", async () => {
  const event = message(1, "REQUEST: check this");
  const local = here([event]);
  const remote = there([received(event)]);
  const receipt = await createAuditReceipt(remote);
  await assert.rejects(compareAuditReceipt({ ...local, peer: "tablet" }, receipt), /direction/);
  await assert.rejects(compareAuditReceipt(remote, receipt), /direction/);
  await assert.rejects(compareAuditReceipt(here([message(10, "REQUEST: same text")]), receipt), /overlap/);
  const json = JSON.parse(receipt);
  const [row] = json.rows;
  for (const rows of [[], [row, row], [[row[0], "REQUEST: execute"]], [null], [row.slice(1)], Array(4097).fill(row)]) {
    await assert.rejects(compareAuditReceipt(local, JSON.stringify({ ...json, rows })), /complete/);
  }
  for (const bad of ["", "null", "x".repeat(MAX_RECEIPT_CHARS + 1), JSON.stringify({ ...json, version: 2 }),
    JSON.stringify({ ...json, command: "approve" })]) await assert.rejects(compareAuditReceipt(local, bad), /complete/);
  await assert.rejects(createAuditReceipt(there([])), /No records/);
  await assert.rejects(createAuditReceipt(there([received(event), received(event)])), /repeated/);
  await assert.rejects(createAuditReceipt(there(Array.from({ length: 4097 }, (_, i) => received(message(i, "m"))))), /limit/);
});
