import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { checkProvider } from "../scripts/check-aurelia-provider.mjs";

const fixture = new URL("../src-tauri/tests/fixtures/aurelia_wire/context-share-delivery.json", import.meta.url);
const approvedPlace = JSON.parse(readFileSync(fixture, "utf8")).payload.content.data.entities[0].place;

// Simulate the sessions used by the probe. No installed provider or HUD.
function simulate(change = () => {}, { acceptRedirected = false, acceptReusedGrant = false, observeSession = () => {} } = {}) {
  let session = 0;
  return checkProvider(async (run, { interrupt = false } = {}) => {
    const id = randomUUID();
    session++;
    observeSession(interrupt);
    const grants = new Map();
    await run(id, async ({ request, decision, delivery }) => {
      const { grant_id, context_id, context_revision, context_sha256, content } = delivery.payload;
      const [appointment] = content.data.entities;
      if (decision.payload.decision !== "approved" || Date.parse(delivery.expires_at) <= Date.now()
          || request.payload.descriptor.content_kind !== "window-entities"
          || appointment.place !== approvedPlace || delivery.destination.instance_id !== id
          || (!acceptRedirected && decision.destination.instance_id !== id)) return null;
      const existing = grants.get(grant_id);
      if (existing && existing.delivery !== delivery.message_id && !acceptReusedGrant) return null;
      const receipt = existing ?? {
        delivery: delivery.message_id, reply: randomUUID(), ids: [randomUUID(), randomUUID(), randomUUID()],
      };
      grants.set(grant_id, receipt);
      const { ids } = receipt;
      // The fixtures use fixed-width UTC timestamps, so lexical order is chronological.
      const expires = [decision.payload.valid_until, decision.expires_at, delivery.expires_at].sort()[0];
      const reply = {
        wire_version: "1.0", message_type: "aurelia.context.result",
        message_id: receipt.reply, idempotency_key: "consilium-result-" + delivery.message_id,
        sent_at: delivery.sent_at, expires_at: expires,
        correlation_id: request.correlation_id, causation_id: delivery.message_id,
        source: { ...delivery.destination }, destination: { ...request.source },
        payload: {
          request_message_id: request.message_id, grant_id, context_id, context_revision, context_sha256,
          status: "complete",
          result: {
            schema_id: "aurelia.result.cards.v1", proposals: [],
            cards: [
              { card_id: ids[0], kind: "calendar", title: "Calendar", data: { starts_at: appointment.starts_at } },
              { card_id: ids[1], kind: "map", title: "Map", data: { search_text: appointment.place } },
              { card_id: ids[2], kind: "contact", title: "Contact", data: { display_name: appointment.person } },
            ],
          },
        },
      };
      change(reply, session);
      return reply;
    });
  });
}

test("synthetic appointment checks accept matching cards on all connections", async () => {
  const replies = [];
  await simulate((_, session) => replies.push(session));
  assert.deepEqual(replies, [1, 1, 1, 2, 3, 3]);
});

const extendDeadline = session => (reply, current) => {
  if (session === current) reply.expires_at = new Date(Date.parse(reply.expires_at) + 1).toISOString();
};

for (const [name, change] of [
  ["wrong HUD", r => { r.destination.instance_id = "other"; }],
  ["missing result ID", r => { delete r.message_id; }],
  ["misbound result key", r => { r.idempotency_key = "other"; }],
  ["missing card ID", r => { delete r.payload.result.cards[0].card_id; }],
  ["duplicate card IDs", r => { r.payload.result.cards[1].card_id = r.payload.result.cards[0].card_id; }],
  ["result sent at expiry", r => { r.sent_at = r.expires_at; }],
  ["extended delivery deadline", extendDeadline(1)],
  ["extended decision deadline", extendDeadline(2)],
  ["extended grant deadline", extendDeadline(3)],
  ["different grant", r => { r.payload.grant_id = "other"; }],
  ["different snapshot", r => { r.payload.context_revision++; }],
  ["wrong map data", r => { r.payload.result.cards[1].data.search_text = "Elsewhere"; }],
  ["extra contact field", r => { r.payload.result.cards[2].data.notes = "unexpected"; }],
  ["proposed action", r => { r.payload.result.proposals.push({ kind: "create" }); }],
  ["status alone on reconnect", (r, session) => { if (session === 2) delete r.payload.result; }],
]) {
  test("synthetic appointment checks reject " + name, async () => {
    await assert.rejects(simulate(change), assert.AssertionError);
  });
}

test("the probe rejects a provider that accepts a second exchange against the same grant", async () => {
  await assert.rejects(simulate(() => {}, { acceptReusedGrant: true }), /new exchange cannot reuse an accepted grant/);
});

test("the probe exercises provider loss between clean sessions", async () => {
  const endings = [];
  const grants = new Set();
  await simulate(reply => grants.add(reply.payload.grant_id),
    { observeSession: interrupt => endings.push(interrupt) });
  assert.deepEqual(endings, [false, true, false]);
  assert.equal(grants.size, 4, "two distinct grants in the first session, one on each reconnect");
});

test("the probe rejects a provider that accepts a redirected delivery after loss", async () => {
  // This faulty recipient checks only the delivery's destination, not the decision's.
  await assert.rejects(simulate(() => {}, { acceptRedirected: true }),
    /retargeted delivery cannot reuse an old decision/);
});
