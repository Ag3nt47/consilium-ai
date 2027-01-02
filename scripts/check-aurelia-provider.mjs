// Exercise only synthetic data and a disposable child process. Pass the executable explicitly.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createInterface } from "node:readline";
import { once } from "node:events";

const fixture = async name => JSON.parse(await readFile(new URL(
  "../src-tauri/tests/fixtures/aurelia_wire/context-share-" + name + ".json", import.meta.url), "utf8"));
const templates = { request: await fixture("request"), decision: await fixture("approved"), delivery: await fixture("delivery") };

function exchange(instance, ageMs = 0, firstExpiry = "grant") {
  const { request, decision, delivery } = structuredClone(templates);
  // A new approval is a new exchange, not the old grant with an edited route.
  const correlation = randomUUID();
  for (const message of [request, decision, delivery]) {
    message.message_id = randomUUID();
    message.correlation_id = correlation;
    message.idempotency_key = "appointment-trial:" + message.message_id;
  }
  decision.causation_id = decision.payload.request_message_id = delivery.payload.request_message_id = request.message_id;
  delivery.causation_id = decision.message_id;
  decision.payload.grant_id = delivery.payload.grant_id = randomUUID();
  const now = Date.now() - ageMs;
  const at = seconds => new Date(now + 1000 * seconds).toISOString();
  request.sent_at = at(-5);
  request.expires_at = at(90);
  request.payload.captured_at = delivery.payload.captured_at = at(-6);
  decision.payload.decided_at = at(-4);
  decision.sent_at = at(-3);
  // Vary which approval boundary is earliest, keeping the exchange valid.
  decision.expires_at = at(firstExpiry === "decision" ? 45 : 60);
  decision.payload.valid_until = at(firstExpiry === "grant" ? 45 : 60);
  delivery.expires_at = at(firstExpiry === "delivery" ? 45 : 60);
  delivery.sent_at = at(-2);
  decision.destination.instance_id = delivery.source.instance_id = delivery.destination.instance_id = instance;
  return { request, decision, delivery };
}

async function session(bin, run, { interrupt = false } = {}) {
  const child = spawn(bin, ["--aurelia-provider-stdio"], { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
  const timer = setTimeout(() => child.kill(), 15_000);
  const done = once(child, "close");
  // Observe an early spawn error even when no greeting arrives.
  done.catch(() => {});
  let diagnosticBytes = 0;
  child.stderr.on("data", bytes => { diagnosticBytes += bytes.length; });
  const lines = createInterface({ input: child.stdout, crlfDelay: Infinity })[Symbol.asyncIterator]();
  async function receive() {
    const line = await lines.next();
    assert.ok(!line.done, "Provider closed the pipe before answering.");
    return JSON.parse(line.value);
  }
  const send = value => {
    child.stdin.write(JSON.stringify(value) + "\n");
    return receive();
  };
  try {
    const greeting = await receive();
    assert.equal(greeting.wire_version, "1.0");
    assert.match(greeting.provider_instance_id, uuidV4);
    await run(greeting.provider_instance_id, send);
    if (interrupt) {
      // Only the disposable child spawned above: model an unexpected provider loss.
      assert.equal(child.kill("SIGKILL"), true, "Provider should still be running.");
      assert.deepEqual(await done, [null, "SIGKILL"], "Provider should have been interrupted.");
    } else {
      child.stdin.end();
      const [status] = await done;
      assert.equal(status, 0, "Provider should stop on EOF.");
    }
    assert.equal(diagnosticBytes, 0, "The provider should not log private data.");
  } finally {
    clearTimeout(timer);
    if (child.exitCode === null && !child.killed) child.kill();
  }
}

const uuidV4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
function deadline({ decision, delivery }) {
  return Math.min(Date.parse(decision.payload.valid_until), Date.parse(decision.expires_at), Date.parse(delivery.expires_at));
}

function checkResult(reply, { request, decision, delivery }) {
  assert.equal(reply?.wire_version, "1.0");
  assert.equal(reply.message_type, "aurelia.context.result");
  assert.match(reply.message_id ?? "", uuidV4);
  assert.equal(reply.idempotency_key, "consilium-result-" + delivery.message_id);
  const expiry = deadline({ decision, delivery });
  const sent = Date.parse(reply.sent_at);
  assert.ok(sent >= Date.parse(delivery.sent_at) && sent < expiry, "Reply must fall inside the delivery window.");
  assert.equal(Date.parse(reply.expires_at), expiry, "Reply must expire at the earliest approval boundary.");
  assert.equal(reply.correlation_id, request.correlation_id);
  assert.equal(reply.causation_id, delivery.message_id);
  assert.deepEqual(reply.source, delivery.destination);
  assert.deepEqual(reply.destination, request.source);

  const { payload } = reply;
  assert.equal(payload?.status, "complete");
  assert.equal(payload.request_message_id, request.message_id);
  for (const field of ["grant_id", "context_id", "context_revision", "context_sha256"]) {
    assert.equal(payload[field], decision.payload[field], field);
  }

  const { result } = payload;
  assert.equal(result?.schema_id, "aurelia.result.cards.v1");
  assert.deepEqual(result.proposals, []);
  const [{ starts_at, place, person }] = delivery.payload.content.data.entities;
  assert.ok(Array.isArray(result.cards));
  const ids = result.cards.map(card => card.card_id);
  for (const id of ids) assert.match(id ?? "", uuidV4);
  assert.equal(new Set(ids).size, 3, "Each approved card needs its own ID.");
  assert.deepEqual(result.cards.map(({ kind, data }) => ({ kind, data })), [
    { kind: "calendar", data: { starts_at } },
    { kind: "map", data: { search_text: place } },
    { kind: "contact", data: { display_name: person } },
  ]);
}

export async function checkProvider(runSession) {
  let prior;
  await runSession(async (id, send) => {
    prior = exchange(id, 0, "delivery");
    const denied = structuredClone(prior);
    denied.decision.payload.decision = "denied";
    assert.equal(await send(denied), null);
    assert.equal(await send(exchange(id, 150_000)), null);
    for (const kind of ["semantic-target", "selection"]) {
      const wrong = structuredClone(prior);
      wrong.request.payload.descriptor.content_kind = kind;
      assert.equal(await send(wrong), null);
    }
    const changed = structuredClone(prior);
    changed.delivery.payload.content.data.entities[0].place = "Another place";
    assert.equal(await send(changed), null);
    const ok = await send(prior);
    checkResult(ok, prior);
    // A new message chain has its own IDs, keys and correlation. Change only
    // its grant, then check the unmodified exchange as a positive control.
    const another = exchange(id);
    const reused = structuredClone(another);
    reused.decision.payload.grant_id = reused.delivery.payload.grant_id = prior.decision.payload.grant_id;
    assert.equal(await send(reused), null, "A new exchange cannot reuse an accepted grant.");
    assert.deepEqual(await send(prior), ok, "A retry should return the exact result.");
    checkResult(await send(another), another);
  });
  await runSession(async (id, send) => {
    assert.notEqual(id, prior.delivery.destination.instance_id);
    assert.equal(await send(prior), null, "An old decision cannot be replayed on reconnect.");
    const fresh = exchange(id, 0, "decision");
    checkResult(await send(fresh), fresh);
    prior = fresh;
  }, { interrupt: true });
  await runSession(async (id, send) => {
    assert.notEqual(id, prior.delivery.destination.instance_id);
    assert.ok(deadline(prior) > Date.now(), "The lost grant must still be within its deadline.");
    assert.equal(await send(prior), null, "A lost provider's decision cannot be replayed.");
    const redirected = structuredClone(prior);
    // Keep the old decision and its causally matching delivery source. Change
    // only the destination, as a careless provider reconnect might do.
    redirected.delivery.destination.instance_id = id;
    assert.equal(await send(redirected), null, "A retargeted delivery cannot reuse an old decision.");
    const fresh = exchange(id);
    const result = await send(fresh);
    checkResult(result, fresh);
    assert.deepEqual(await send(fresh), result, "A fresh grant should still be retryable.");
  });
}

if (import.meta.main ?? (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url))) {
  if (process.argv.length !== 3) throw new Error("Pass the path to a Consilium executable.");
  const bin = resolve(process.argv[2]);
  await checkProvider((run, options) => session(bin, run, options));
  console.log("Passed synthetic appointment denial, expiry, edits, three distinct card IDs, earliest reply deadline, rejected grant reuse, retry, EOF, abrupt provider loss, rejected old/redirected grants and fresh reconnect.");
}
