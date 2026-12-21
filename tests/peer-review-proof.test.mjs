import assert from "node:assert/strict";
import test from "node:test";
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
