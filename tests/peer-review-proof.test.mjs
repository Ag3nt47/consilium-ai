import assert from "node:assert/strict";
import test from "node:test";
import { handledCommands } from "../src/command-state.mjs";
import { peerCloudReviewProof } from "../src/peer-review-proof.mjs";

const receipt = {
  invitation: "review-1",
  item: { event_id: "ev:mac/original", index: 2, kind: "request", digest: "a".repeat(64), sender: "qwen" },
  reviewer: "claude", action: "deny", completed: true, quote: "Continue?",
};
function event(proof = receipt) {
  return { sender: "consilium", kind: "system", via: "Mac", source_event: "ev:mac/review-result",
    text: `Peer cloud review outcome: ${JSON.stringify(proof)}` };
}

test("only completed authenticated origin decisions become peer review evidence", () => {
  assert.deepEqual(peerCloudReviewProof(event()), receipt);
  assert.equal(peerCloudReviewProof({ ...event(), sender: "qwen" }), null);
  assert.equal(peerCloudReviewProof({ ...event(), via: null }), null);
  assert.equal(peerCloudReviewProof({ ...event(), source_event: "ev:other/review-result" }), null);
  assert.equal(peerCloudReviewProof(event({ ...receipt, completed: false })), null);
  assert.equal(peerCloudReviewProof(event({ ...receipt, action: "hold" })), null);
});

test("a command acceptance or edit never proves execution", () => {
  const command = { ...receipt, item: { ...receipt.item, kind: "command" }, quote: "powershell\nGet-Date" };
  assert.deepEqual(peerCloudReviewProof(event(command)), command);
  assert.equal(peerCloudReviewProof(event({ ...command, action: "approve" })), null);
  assert.equal(peerCloudReviewProof(event({ ...command, action: "edit" })), null);
});

test("a saved peer review requires different agents for the item and the verdict", () => {
  for (const id of ["human", "consilium", " ", "other model", null]) {
    assert.equal(peerCloudReviewProof(event({ ...receipt, reviewer: id })), null);
    assert.equal(peerCloudReviewProof(event({ ...receipt, item: { ...receipt.item, sender: id } })), null);
  }
  assert.equal(peerCloudReviewProof(event({ ...receipt, reviewer: receipt.item.sender, action: "approve" })), null);
});

test("the note and reviewed item must both have canonical source IDs", () => {
  const review = (node, id) => ({ ...receipt, item: { ...receipt.item, event_id: "ev:" + node + "/" + id } });
  const proof = (node, id) => peerCloudReviewProof({ ...event(review(node, id)), source_event: "ev:" + node + "/note" });
  const node = "A._-" + "x".repeat(60);
  const id = "y".repeat(128);
  assert.deepEqual(proof(node, id), review(node, id));
  assert.equal(proof(node + "z", id), null);
  assert.equal(proof("other node", id), null);
  for (const invalid of [id + "z", "bad id", "x:y", "non/ascii", "café"]) {
    assert.equal(proof("mac", invalid), null);
    assert.equal(peerCloudReviewProof({ ...event(), source_event: "ev:mac/" + invalid }), null);
  }
});

test("a self-review cannot mark a mirrored command denied in either arrival order", () => {
  const source = { id: "mirror", sender: receipt.item.sender, kind: "message", via: "Mac", source_event: receipt.item.event_id };
  const command = { ...receipt, item: { ...receipt.item, kind: "command" }, quote: "powershell\nGet-Date" };
  const quote = (_, index) => index === command.item.index ? command.quote : null;
  const invalid = event({ ...command, reviewer: source.sender });
  for (const events of [[invalid, source], [source, invalid]]) {
    assert.equal(handledCommands(events, quote).size, 0);
  }
  assert.equal(handledCommands([event(command), source], quote).get("mirror#2"), "denied");
});
