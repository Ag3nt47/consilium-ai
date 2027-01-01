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
  const report = { matching: 2, changed: [3], missing: [4], proofIds: 0, proofDetails: 0, onlyThere: 1 };
  assert.deepEqual(await compareAuditReceipt(local, receipt), report);
  assert.deepEqual(await compareAuditReceipt(local, receipt), report, "comparing again is inert");
});

test("ordinary messages establish overlap but are never counted as audit findings", async () => {
  const anchor = message(1, "Project discussion");
  const receipt = await createAuditReceipt(there([received(anchor)]));
  const report = await compareAuditReceipt(here([anchor, message(2, "Approved: waiting")]), receipt);
  assert.deepEqual(report, { matching: 0, changed: [], missing: [2], proofIds: 0, proofDetails: 0, onlyThere: 0 });
  const modified = await compareAuditReceipt(here([{ ...anchor, text: "REQUEST: later edit" }]), receipt);
  assert.deepEqual(modified.changed, [1]);
});

const system = { kind: "system", sender: "consilium" };
const proof = {
  completed: true, action: "deny", reviewer: "reviewer", invitation: "invite-9",
  item: { event_id: "event-7", sender: "assistant", kind: "request", index: 1, digest: "b".repeat(64) },
};
const review = data => message(1, "Cloud review outcome: " + JSON.stringify(data), system);
const approval = refs => message(2, "Auto-continue: auto-approved because Auto-run this chat is on:\nAuto-approval request refs: " + JSON.stringify(refs), system);
const importedApproval = refs => ({
  ...received(approval([])),
  text: "Auto-continue: the peer auto-approved 1 ordinary request(s)\nPeer auto-approval request refs: " + JSON.stringify(refs),
});

test("receipt 2 compares the actual decision and canonical request references across rewritten notes", async () => {
  const imported = [
    { ...received(review(proof)), text: "Peer cloud review outcome: " + JSON.stringify({
      ...proof, quote: "private quote", item: { ...proof.item, event_id: "ev:workstation/event-7" },
    }) },
    importedApproval([["ev:workstation/event-7", 1]]),
  ];
  const receipt = await createAuditReceipt(there(imported));
  assert.equal(JSON.parse(receipt).version, 2);
  assert.doesNotMatch(receipt, /private|deny|reviewer|invite|assistant|event-7|workstation|approval/);
  const local = approval([["event-7", 1]]);
  const admitted = review({ ...proof, action: "approve", item: { ...proof.item, kind: "command" } });
  await assert.rejects(compareAuditReceipt(here([admitted]), receipt), /proof details/);
  assert.deepEqual(await compareAuditReceipt(here([review(proof), local]), receipt),
    { matching: 0, changed: [], missing: [], proofIds: 0, proofDetails: 2, onlyThere: 0 });
  for (const patch of [
    { action: "approve" }, { reviewer: "other" }, { invitation: "another" },
    { item: { ...proof.item, event_id: "event-8" } }, { item: { ...proof.item, index: 2 } },
    { item: { ...proof.item, digest: "a".repeat(64) } }, { item: { ...proof.item, kind: "command" } },
  ]) {
    const changed = here([review({ ...proof, ...patch }), approval([["event-7", 0]])]);
    assert.deepEqual((await compareAuditReceipt(changed, receipt)).changed, [1, 2]);
  }
});

test("incomplete, foreign and malformed approval targets do not compare as matches", async () => {
  for (const refs of [[], [["ev:elsewhere/event-7", 0]], [["ev:workstation/event-7", -1]], [["event-7", 0]], [[1, 0]]]) {
    await assert.rejects(createAuditReceipt(there([importedApproval(refs)])), /proof details/);
  }
  const receipt = await createAuditReceipt(there([importedApproval([["ev:workstation/event-7", 1]])]));
  await assert.rejects(compareAuditReceipt(here([review({ completed: true, action: "approve" })]), receipt), /proof details/);
});

test("old receipts count identity-only matches separately from decision details", async () => {
  // Generated by v1 for an imported approval. Its decision was not fingerprinted.
  const legacy = {
    version: 1,
    salt: "254bb144e58ffba4152249b38a58ee8d99d0d7900c40f941c941a4f0ddfd5782",
    pair: "d9ea64ca7a76743cfbc8cce38947105663224472dbaaa00820d674b4958be800",
    rows: [["014e3af251e612a77dbec38c9a1df17c83e35d2f30f7470212435e8cad9b8f99",
      "179f65519a971ce88d4a6781be7ab9de4277f6bdc591bf499a4149dd30cd49f9"]],
  };
  const local = here([review(proof)]);
  const result = await compareAuditReceipt(local, JSON.stringify(legacy));
  assert.equal(result.proofIds, 1);
  assert.equal(result.proofDetails, 0);
  await assert.rejects(compareAuditReceipt(local, JSON.stringify({ ...legacy, version: 2 })), /direction/);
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
  for (const bad of ["", "null", "x".repeat(MAX_RECEIPT_CHARS + 1), JSON.stringify({ ...json, version: 3 }),
    JSON.stringify({ ...json, command: "approve" })]) await assert.rejects(compareAuditReceipt(local, bad), /complete/);
  await assert.rejects(createAuditReceipt(there([])), /No records/);
  await assert.rejects(createAuditReceipt(there([received(event), received(event)])), /repeated/);
  await assert.rejects(createAuditReceipt(there(Array.from({ length: 4097 }, (_, i) => received(message(i, "m"))))), /limit/);
});
