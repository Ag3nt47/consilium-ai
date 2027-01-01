import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { checkProvider } from "../scripts/check-aurelia-provider.mjs";

const fixture = new URL("../src-tauri/tests/fixtures/aurelia_wire/context-share-delivery.json", import.meta.url);
const approvedPlace = JSON.parse(readFileSync(fixture, "utf8")).payload.content.data.entities[0].place;

// Simulate just the two sessions used by the probe. No installed provider or HUD.
function simulate(change = () => {}) {
  let session = 0;
  return checkProvider(async run => {
    const id = randomUUID();
    session++;
    const ids = [randomUUID(), randomUUID(), randomUUID()];
    await run(id, async ({ request, decision, delivery }) => {
      const { grant_id, context_id, context_revision, context_sha256, content } = delivery.payload;
      const [appointment] = content.data.entities;
      if (decision.payload.decision !== "approved" || Date.parse(delivery.expires_at) <= Date.now()
          || request.payload.descriptor.content_kind !== "window-entities"
          || appointment.place !== approvedPlace || delivery.destination.instance_id !== id) return null;
      const reply = {
        wire_version: "1.0", message_type: "aurelia.context.result",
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

test("synthetic appointment checks accept matching cards on both connections", async () => {
  const replies = [];
  await simulate((_, session) => replies.push(session));
  assert.deepEqual(replies, [1, 1, 2]);
});

for (const [name, change] of [
  ["wrong HUD", r => { r.destination.instance_id = "other"; }],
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
