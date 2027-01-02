import assert from "node:assert/strict";
import test from "node:test";
import { auditRequestEntries, createAuditReceipt, compareAuditReceipt, MAX_RECEIPT_CHARS } from "../src/audit-receipts.mjs";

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
  const report = { version: 3, matching: 2, changed: [3], missing: [4], proofIds: 0, proofDetails: 0, onlyThere: 1 };
  assert.deepEqual(await compareAuditReceipt(local, receipt), report);
  assert.deepEqual(await compareAuditReceipt(local, receipt), report, "comparing again is inert");
});

test("a message restored from a peer compares by its own original source identity", async () => {
  const original = message(7, "Response to request: Which color?\nCobalt.");
  // Peer history repair can restore a missing event with a new local journal ID,
  // but keeps its canonical source (store::import_once_at_with_trigger).
  const restored = { ...original, id: "restored-7", seq: 91, via: "Laptop",
    source_event: `ev:workstation/${original.id}` };
  const receipt = await createAuditReceipt(there([received(original)]));
  assert.deepEqual(await compareAuditReceipt(here([restored]), receipt),
    { version: 3, matching: 1, changed: [], missing: [], proofIds: 0, proofDetails: 0, onlyThere: 0 });
  const changed = { ...restored, text: "Response to request: Which color?\nAmber." };
  assert.deepEqual((await compareAuditReceipt(here([changed]), receipt)).changed, [91]);
  await assert.rejects(compareAuditReceipt(here([original, restored]), receipt), /repeated identity/);
});

test("recovered local sources do not include another origin, another chat or imported proof notes", async () => {
  const anchor = message(1, "Common discussion");
  const original = message(7, "Approved: compare the copies");
  const copy = { ...original, id: "restored-7", seq: 91, via: "Laptop",
    source_event: `ev:workstation/${original.id}` };
  const receipt = await createAuditReceipt(there([received(anchor), received(original)]));
  const unrelated = [
    { ...copy, source_event: `ev:tablet/${original.id}` },
    { ...copy, source_event: `ev:workstation-other/${original.id}` },
    { ...copy, conversation: "different" },
    { ...copy, id: "restored-proof", source_event: "ev:workstation/proof", kind: "system", sender: "consilium",
      text: "Cloud review outcome: " + JSON.stringify({ completed: true, action: "approve" }) },
  ];
  const local = here([anchor, copy, ...unrelated]);
  const before = structuredClone(local);
  assert.deepEqual(await compareAuditReceipt(local, receipt),
    { version: 3, matching: 1, changed: [], missing: [], proofIds: 0, proofDetails: 0, onlyThere: 0 });
  assert.deepEqual(local, before);
  assert.equal((await compareAuditReceipt(here([anchor, ...unrelated]), receipt)).onlyThere, 1);

  const reply = message(7, "Denied: another change", { conversation: "mirror" });
  const importedReply = { ...reply, id: "peer-reply", seq: 92, conversation: "original", via: "Laptop",
    source_event: `ev:laptop/${reply.id}` };
  const reverse = await createAuditReceipt(here([copy, importedReply]));
  assert.equal(JSON.parse(reverse).rows.length, 1, "only the selected peer enters a receipt");
  assert.deepEqual(await compareAuditReceipt(there([reply, received(original)]), reverse),
    { version: 3, matching: 1, changed: [], missing: [], proofIds: 0, proofDetails: 0, onlyThere: 0 });
});

test("legacy linked imports cannot create missing local audit messages", async () => {
  const anchor = message(1, "Shared discussion");
  const pending = message(2, "Approved: still waiting to sync");
  const imports = [
    message(3, "Denied: imported reply", { via: "Other computer" }),
    message(4, "REQUEST: imported question", { sender: "assistant", via: "Other computer", source_event: null }),
  ];
  const receipt = await createAuditReceipt(there([received(anchor)]));
  const local = here([anchor, pending, ...imports]);
  const before = structuredClone(local);
  assert.deepEqual(await compareAuditReceipt(local, receipt),
    { version: 3, matching: 0, changed: [], missing: [2], proofIds: 0, proofDetails: 0, onlyThere: 0 });
  assert.deepEqual(local, before);
});

test("a legacy import's journal ID alone cannot establish audit overlap", async () => {
  const imported = message(4, "REQUEST: check the result", { sender: "assistant", via: "Laptop" });
  const receipt = await createAuditReceipt(there([received(imported)]));
  await assert.rejects(compareAuditReceipt(here([imported]), receipt), /No source IDs overlap/);
  await assert.rejects(createAuditReceipt(here([imported])), /No records/);
});

test("native phone messages remain local while a bridge name alone cannot establish origin", async () => {
  const phones = ["Signal", "Telegram", "Discord", "Matrix"].map((via, i) =>
    message(i + 1, "Approved: compare copies", { via, signal_group: i ? via.toLowerCase() + ":fixture" : "fixture=" }));
  const copies = phones.map(event => ({ ...received(event), via: event.via, signal_group: null }));
  const receipt = await createAuditReceipt(there(copies));
  const legacy = [
    message(6, "Denied: peer named Signal", { via: "Signal" }),
    message(7, "Denied: blank routing context", { via: "Matrix", signal_group: " " }),
    message(8, "REQUEST: not a human", { sender: "assistant", via: "Signal", signal_group: "fixture=" }),
    message(9, "Denied: unrelated transport", { via: "Laptop", signal_group: "fixture=" }),
    message(10, "Denied: another origin", { via: "Signal", signal_group: "fixture=", source_event: "ev:tablet/other" }),
  ];
  assert.deepEqual(await compareAuditReceipt(here([...phones, ...legacy]), receipt),
    { version: 3, matching: 4, changed: [], missing: [], proofIds: 0, proofDetails: 0, onlyThere: 0 });
  assert.equal((await compareAuditReceipt(here(phones.slice(1)), receipt)).onlyThere, 1);
});

test("ordinary messages establish overlap but are never counted as audit findings", async () => {
  const anchor = message(1, "Project discussion");
  const receipt = await createAuditReceipt(there([received(anchor)]));
  const report = await compareAuditReceipt(here([anchor, message(2, "Approved: waiting")]), receipt);
  assert.deepEqual(report, { version: 3, matching: 0, changed: [], missing: [2], proofIds: 0, proofDetails: 0, onlyThere: 0 });
  const modified = await compareAuditReceipt(here([{ ...anchor, text: "REQUEST: later edit" }]), receipt);
  assert.deepEqual(modified.changed, [1]);
});

test("a changed decision, answer body or withdrawal is visible once per source message", async () => {
  const events = [
    message(1, "approved: export draft"),
    message(2, "Response to request: Where?\nOn the desktop."),
    message(3, "Finished.\nWITHDRAW: all", { sender: "assistant" }),
    message(4, "dENIED: export draft"),
    message(5, "  Withdraw: one\nwithdraw: two", { sender: "assistant" }),
    message(6, "response to request: Which copy?\nThe laptop."),
  ];
  const imported = events.map(received);
  const receipt = await createAuditReceipt(there([
    { ...imported[0], text: "denied: export draft" },
    { ...imported[1], text: "Response to request: Where?\nOn the laptop." },
    { ...imported[2], text: "Finished." },
    ...imported.slice(4),
    received(message(7, "withdraw: another", { sender: "assistant" })),
  ]));
  assert.doesNotMatch(receipt, /export|draft|Where|laptop|Withdraw|another|assistant|event-/i);
  const before = structuredClone(events);
  const result = { version: 3, matching: 2, changed: [1, 2, 3], missing: [4], proofIds: 0, proofDetails: 0, onlyThere: 1 };
  assert.deepEqual(await compareAuditReceipt(here(events), receipt), result);
  assert.deepEqual(await compareAuditReceipt(here(events), receipt), result);
  assert.deepEqual(events, before);
});

test("the log shows the named requests without the response body and ignores unrelated text", async () => {
  assert.deepEqual(auditRequestEntries(message(1, "\n  aPProved: print?")), [{ kind: "approved", text: "print?" }]);
  assert.deepEqual(auditRequestEntries(message(2, "DENIED: sign?")), [{ kind: "denied", text: "sign?" }]);
  assert.deepEqual(auditRequestEntries(message(3, "  RESPONSE TO REQUEST: where?\r\nPrivate answer")),
    [{ kind: "response", text: "where?" }]);
  assert.deepEqual(auditRequestEntries(message(4, "Done.\r\n  WITHDRAW: print?  \nwithdraw: all", { sender: "assistant" })),
    [{ kind: "withdrawn", text: "print?" }, { kind: "withdrawn", text: "all" }]);
  assert.deepEqual(auditRequestEntries(message(5, "Request: print?\nwithdraw: print?\nREQUEST: print?", { sender: "assistant" })),
    [{ kind: "request", text: "print?" }, { kind: "withdrawn", text: "print?" }, { kind: "request", text: "print?" }]);
  const anchors = [
    message(1, "Discussion\nApproved: example"), message(2, "withdraw: all"),
    message(3, "Response to request: \nJust text"), message(4, "DENIED:  "),
    message(5, "Approved: example", { sender: "assistant" }),
    message(6, "Example WITHDRAW: all\nWITHDRAW: \nJust text", { sender: "assistant" }),
  ];
  for (const event of anchors) assert.deepEqual(auditRequestEntries(event), []);
  const receipt = await createAuditReceipt(there(anchors.map(received)));
  assert.ok(JSON.parse(receipt).rows.every(([, value]) => value === null));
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

test("the receipt compares the actual decision and canonical request references across rewritten notes", async () => {
  const imported = [
    { ...received(review(proof)), text: "Peer cloud review outcome: " + JSON.stringify({
      ...proof, quote: "private quote", item: { ...proof.item, event_id: "ev:workstation/event-7" },
    }) },
    importedApproval([["ev:workstation/event-7", 1]]),
  ];
  const receipt = await createAuditReceipt(there(imported));
  assert.equal(JSON.parse(receipt).version, 3);
  assert.doesNotMatch(receipt, /private|deny|reviewer|invite|assistant|event-7|workstation|approval/);
  const local = approval([["event-7", 1]]);
  const admitted = review({ ...proof, action: "approve", item: { ...proof.item, kind: "command" } });
  await assert.rejects(compareAuditReceipt(here([admitted]), receipt), /proof details/);
  assert.deepEqual(await compareAuditReceipt(here([review(proof), local]), receipt),
    { version: 3, matching: 0, changed: [], missing: [], proofIds: 0, proofDetails: 2, onlyThere: 0 });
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

test("a real v2 receipt keeps its proof coverage and reports limited decision coverage", async () => {
  // Generated by v2 for a response, an automatic approval and a human approval.
  const legacy = {
    version: 2,
    salt: "c89b2b963e2c9c2937d61c10f0759c768b399dd83e28f7651c1ed7309dbf8590",
    pair: "dbe18e0110c71b283d98792c385f7307dcbd89c75acee4d73be61dfa51160e0f",
    rows: [
      ["070a15def1003c0795d3ef1de8fdbc8ea1e44aa0f16ed46e1f515d317861ceb3",
        "f93e6a4a5d9994127469011bd22d5d9db213609746ecd0d211e7f4eabbd425bf"],
      ["c5cb93386471b027d945aa991d3e488d4110f74e71b9e84527a90fae4cf3e26a", null],
      ["c97b51ba8eda17bb4f4971e101c3350e94b57bf5df4191bf089142637667ef25",
        "c4f348bc83953b7639c86058dd7a29bb9d2715bf7da0996fa51eeffedee11b61"],
    ],
  };
  const local = here([message(1, "Response to request: where?\nThis folder."), approval([["event-7", 1]]), message(3, "Approved: same")]);
  assert.deepEqual(await compareAuditReceipt(local, JSON.stringify(legacy)),
    { version: 2, matching: 1, changed: [], missing: [], proofIds: 0, proofDetails: 1, onlyThere: 0 });
  await assert.rejects(compareAuditReceipt(local, JSON.stringify({ ...legacy, version: 3 })), /direction/);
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
  assert.equal(result.version, 1);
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
  for (const bad of ["", "null", "x".repeat(MAX_RECEIPT_CHARS + 1), JSON.stringify({ ...json, version: 4 }),
    JSON.stringify({ ...json, command: "approve" })]) await assert.rejects(compareAuditReceipt(local, bad), /complete/);
  await assert.rejects(createAuditReceipt(there([])), /No records/);
  await assert.rejects(createAuditReceipt(there([received(event), received(event)])), /repeated/);
  await assert.rejects(createAuditReceipt(there(Array.from({ length: 4097 }, (_, i) => received(message(i, "m"))))), /limit/);
});

test("a matched audit review requires separate agents on both sides", async () => {
  const imported = data => ({
    ...received(review(data)), text: "Peer cloud review outcome: " + JSON.stringify({
      ...data, quote: "example", item: { ...data.item, event_id: "ev:workstation/event-7" },
    }),
  });
  const valid = await createAuditReceipt(there([imported(proof)]));
  assert.equal((await compareAuditReceipt(here([review(proof)]), valid)).proofDetails, 1);
  for (const reviewer of [proof.item.sender, "human", "consilium", " "]) {
    const invalid = { ...proof, reviewer };
    await assert.rejects(createAuditReceipt(there([imported(invalid)])), /proof details/);
    await assert.rejects(compareAuditReceipt(here([review(invalid)]), valid), /proof details/);
  }
});
