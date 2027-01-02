import test from "node:test";
import assert from "node:assert/strict";
import { createHash, randomUUID } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { checkTrial } from "../scripts/linked-harness-check.mjs";

function launchScope(chat, pilot, workspace = null, access = "chat") {
  const fields = ["local-harness-v1", chat, pilot, workspace, access];
  return createHash("sha256").update(JSON.stringify(fields)).digest("hex");
}

function trial(t) {
  const dir = mkdtempSync(join(tmpdir(), "harness-private-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const owner = join(dir, "owner"), linked = join(dir, "linked");
  for (const folder of [owner, linked]) mkdirSync(join(folder, "conversations"), { recursive: true });
  const source = randomUUID(), mirror = randomUUID(), run = randomUUID();
  const path = (id) => join(id === source ? owner : linked, "conversations", id);
  const write = (id, meta, ...events) => {
    writeFileSync(path(id) + ".json", JSON.stringify({ id, created: 20, ...meta }));
    writeFileSync(path(id) + ".jsonl", events.map((event, i) => JSON.stringify({
      conversation: id, seq: i + 1, kind: "message", sender: "human", id: randomUUID(), ...event,
    }) + "\n").join(""));
  };
  const start = { id: randomUUID(), text: "LH771-OWNER private-marker" };
  write(source, {}, start);
  const before = ["owner", owner, source];
  const result = checkTrial(before);
  assert.ok(result.ok);
  const code = result.message.split(" ").at(-1);
  assert.match(code, /^LH771-RUN-[a-f0-9]{20}$/);
  const imported = { text: start.text, via: "private-node", source_event: "ev:private-node/" + start.id };
  write(mirror, { mirrored_at: 10 }, imported);
  const request = { harness: true, to: ["private-pilot"], text: "@private-pilot Task\n" + code };
  write(run, {}, request);
  const after = ["linked", linked, mirror, run, code, "chat"];
  return { before, after, write, source, start, mirror, imported, run, request, path, code };
}

test("matches the original event on a separate fixture and distinguishes project from Chat files", (t) => {
  const { before, after, run, request, write, path } = trial(t);
  const prior = readFileSync(path(run) + ".jsonl");
  assert.equal(checkTrial(after).ok, true);
  assert.deepEqual(readFileSync(path(run) + ".jsonl"), prior);
  assert.equal(checkTrial(before).ok, true);
  const project = [...after.slice(0, -1), "project"];
  assert.equal(checkTrial(project).ok, false);
  write(run, { workspace: "private-project" }, request, { sender: "private-pilot", text: "OK" });
  assert.equal(checkTrial(project).ok, true);
  assert.equal(checkTrial(after).ok, false);
});

test("rejects an unrelated mirror, an ordinary chat and source contamination on either side", (t) => {
  const { before, after, write, source, start, mirror, imported, request } = trial(t);
  for (const [meta, event] of [
    [{}, imported], [{ mirrored_at: 10 }, { ...imported, source_event: "ev:private-node/" + randomUUID() }],
    [{ mirrored_at: 10 }, { ...imported, text: imported.text + request.text }],
  ]) {
    write(mirror, meta, event);
    assert.equal(checkTrial(after).ok, false);
  }
  write(source, {}, start, request);
  assert.equal(checkTrial(before).ok, false);
});

test("rejects copied history, imported runs, wrong targets, attachments and stale runs", (t) => {
  const { after, write, run, request, start } = trial(t);
  for (const change of [
    { harness: false }, { via: "private-node" }, { trigger: randomUUID() }, { source_event: "external" },
    { to: ["other"] }, { to: ["private-pilot", "other"] }, { text: "@private-pilot unrelated" },
    { text: request.text + " LH771-DRAFT" }, { text: request.text + "extra" },
    { attachments: ["private-file"] }, { seen: [start.id] }, { text: request.text + " LH771-OWNER" },
  ]) {
    write(run, {}, { ...request, ...change });
    assert.equal(checkTrial(after).ok, false);
  }
  for (const meta of [{ mirrored_at: 20 }, { created: 9 }]) {
    write(run, meta, request);
    assert.equal(checkTrial(after).ok, false);
  }
  write(run, {}, { sender: "other", text: "private-text" }, request);
  assert.equal(checkTrial(after).ok, false);
});

test("read failures and invalid input never print private data or accept a partial journal", (t) => {
  const { after, before, run, source, path } = trial(t);
  const file = path(run) + ".jsonl";
  for (const args of [before, after, ["owner", "private-folder", source], ["owner", "private-folder", "../private"]]) {
    const report = JSON.stringify(checkTrial(args));
    assert.ok(!report.includes("private") && !report.includes(source) && !report.includes(run));
  }
  for (const bad of [readFileSync(file, "utf8").trimEnd(), "private malformed input\n", "x".repeat(1024 * 1024 + 1)]) {
    writeFileSync(file, bad);
    const result = checkTrial(after);
    assert.ok(!result.ok && !result.message.includes("private"));
  }
  if (process.platform !== "win32") {
    rmSync(file);
    symlinkSync(path(source) + ".jsonl", file);
    assert.match(checkTrial(after).message, /direct/);
  }
});

test("the reply check needs one locally triggered message from the selected pilot", (t) => {
  const { after, run, request, start, write } = trial(t);
  const strict = [...after, "--require-reply"];
  assert.equal(checkTrial(after).ok, true);
  assert.equal(checkTrial(strict).ok, false);
  const first = { ...request, id: randomUUID(), harness_scope: launchScope(run, request.to[0]) };
  const note = { sender: "consilium", kind: "system", text: "Working", seen: [first.id], id: randomUUID() };
  const reply = { sender: first.to[0], text: "OK", trigger: first.id, seen: [first.id] };
  write(run, {}, first, note, reply);
  assert.equal(checkTrial(strict).ok, true);
  assert.equal(checkTrial([...after, "--unexpected"]).ok, false);
  for (const change of [
    { sender: "other" }, { kind: "error" }, { text: "  " },
    { trigger: undefined }, { trigger: note.id }, { trigger: start.id }, { id: first.id },
    { via: "private-node" }, { source_event: "ev:private-node/" + start.id },
    { signal_group: "private-group" }, { seen: [first.id, start.id] }, { seen: first.id },
  ]) {
    write(run, {}, first, note, { ...reply, ...change });
    const result = checkTrial(strict);
    assert.equal(result.ok, false);
    assert.ok(!result.message.includes("private") && !result.message.includes(start.id));
  }
  write(run, {}, first, note, reply, reply);
  assert.equal(checkTrial(strict).ok, false);
  write(run, {}, first, { ...note, seen: [note.id] }, reply);
  assert.equal(checkTrial(strict).ok, false);
});

test("reply evidence requires this local launch, destination and Chat access", (t) => {
  const { after, run, request, write } = trial(t);
  const first = { ...request, id: randomUUID() };
  const pilot = first.to[0];
  const reply = { sender: pilot, text: "OK", trigger: first.id };
  for (const [mode, workspace] of [["chat", null], ["project", "C:\\private\\café\\東京"]]) {
    const args = [...after.slice(0, -1), mode];
    const strict = [...args, "--require-reply"];
    const scope = launchScope(run, pilot, workspace);
    write(run, { workspace }, { ...first, harness_scope: scope }, reply);
    assert.equal(checkTrial(strict).ok, true);

    // An ordinary local harness has the same message shape without a launch record.
    write(run, { workspace }, first, reply);
    assert.equal(checkTrial(args).ok, true);
    assert.equal(checkTrial(strict).ok, false);
    for (const wrong of [
      null, [scope], "private-invalid",
      launchScope(randomUUID(), pilot, workspace),
      launchScope(run, "other-pilot", workspace),
      launchScope(run, pilot, "private-other-folder"),
      launchScope(run, pilot, workspace, "read"),
    ]) {
      write(run, { workspace }, { ...first, harness_scope: wrong }, reply);
      const result = checkTrial(strict);
      assert.equal(result.ok, false);
      assert.match(result.message, /local launch/);
      assert.doesNotMatch(result.message, /private|[a-f0-9]{20}/);
      assert.ok(!result.message.includes(run));
    }
  }
});

test("the trial rejects draft leaks outside the message body and ambiguous event identities", (t) => {
  const { before, source, start, write, after, run, request } = trial(t);
  const marker = "private LH771-DRAFT";
  write(source, { title: marker }, start);
  assert.equal(checkTrial(before).ok, false);
  write(source, {}, start, { sender: "other", id: start.id, text: "OK" });
  assert.equal(checkTrial(before).ok, false);
  write(run, { title: "LH771-OWNER" }, request);
  assert.equal(checkTrial(after).ok, false);
  write(run, {}, request, { sender: "other", text: "OK", attachments: [{ name: marker }] });
  const result = checkTrial(after);
  assert.equal(result.ok, false);
  assert.ok(!result.message.includes(marker));
});


test("the dedicated run must contain exactly one trial code, not a mixture of markers", (t) => {
  const { after, run, request, write, code } = trial(t);
  const other = "LH771-RUN-" + (code.endsWith("a") ? "b" : "a").repeat(20);
  // The selected code alone (including ordinary punctuation) remains valid.
  write(run, {}, { ...request, text: request.text + ". Reply OK." });
  assert.equal(checkTrial(after).ok, true);
  for (const text of [
    request.text + "\n" + other, request.text + "\n" + code,
    request.text + " LH771-RUN-", request.text + " prefix" + other,
    "@private-pilot " + other + " " + code,
  ]) {
    write(run, {}, { ...request, text });
    const result = checkTrial(after);
    assert.equal(result.ok, false);
    assert.ok(!result.message.includes(code) && !result.message.includes(other));
  }
});
