// Exercise only synthetic data and a disposable child process. Pass the executable explicitly.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { createInterface } from "node:readline";
import { once } from "node:events";

if (process.argv.length !== 3) throw new Error("Pass the path to a Consilium executable.");
const bin = resolve(process.argv[2]);
const fixture = async name => JSON.parse(await readFile(new URL(
  "../src-tauri/tests/fixtures/aurelia_wire/context-share-" + name + ".json", import.meta.url), "utf8"));
const templates = { request: await fixture("request"), decision: await fixture("approved"), delivery: await fixture("delivery") };

function exchange(instance, ageMs = 0) {
  const { request, decision, delivery } = structuredClone(templates);
  const now = Date.now() - ageMs;
  const at = seconds => new Date(now + 1000 * seconds).toISOString();
  request.sent_at = at(-5);
  request.expires_at = at(90);
  request.payload.captured_at = delivery.payload.captured_at = at(-6);
  decision.payload.decided_at = at(-4);
  decision.sent_at = at(-3);
  decision.expires_at = decision.payload.valid_until = delivery.expires_at = at(60);
  delivery.sent_at = at(-2);
  decision.destination.instance_id = delivery.source.instance_id = delivery.destination.instance_id = instance;
  return { request, decision, delivery };
}

async function session(run) {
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
    assert.match(greeting.provider_instance_id, /^[0-9a-f-]{36}$/);
    await run(greeting.provider_instance_id, send);
    child.stdin.end();
    const [status] = await done;
    assert.equal(status, 0, "Provider should stop on EOF.");
    assert.equal(diagnosticBytes, 0, "The provider should not log private data.");
  } finally {
    clearTimeout(timer);
    if (child.exitCode === null && !child.killed) child.kill();
  }
}

let prior;
await session(async (id, send) => {
  prior = exchange(id);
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
  assert.equal(ok?.message_type, "aurelia.context.result");
  assert.equal(ok.causation_id, prior.delivery.message_id);
  assert.equal(ok.source.instance_id, id);
  assert.deepEqual(ok.payload.result.cards.map(card => card.kind), ["calendar", "map", "contact"]);
  assert.deepEqual(await send(prior), ok, "A retry should return the exact result.");
});
await session(async (id, send) => {
  assert.notEqual(id, prior.delivery.destination.instance_id);
  assert.equal(await send(prior), null, "An old decision cannot be replayed on reconnect.");
  assert.equal((await send(exchange(id)))?.payload.status, "complete");
});
console.log("Passed synthetic appointment denial, expiry, edits, three cards, retry, EOF and reconnect.");
