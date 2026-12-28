// Synthetic state and spies only. No live model store, network or executable.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import test from "node:test";
import { archivePass, candidates, capacity, idle, options, oversized } from "../scripts/archive-oversized-models.mjs";

const GiB = 1024 ** 3;
const now = 1_800_000_000_000;
const hardware = { ram: 16 * GiB, adapters: ["Intel(R) HD Graphics 530", "NVIDIA GeForce", "Virtual Display Driver"], nvidiaMiB: [3072] };
function fixture() {
  const hive = { version: 1, state: "idle", writer_pid: 42, writer_started_ms: now - 60_000, at_ms: now - 2000,
    local: { state: "idle", turns: 0, commands: 0, doing_tasks: 0, board_unreadable: false, turn_probe_failed: false },
    peers: [{ state: "idle", at_ms: now - 3000 }] };
  const power = { writer_pid: 42, at_ms: now - 5000, cards: [{ id: "small", state: "off" }] };
  const model = { name: "llama3.1:70b", details: { format: "gguf", family: "llama" }, size: 41 * GiB, digest: "a".repeat(64) };
  return { hive, power, now, hardware: structuredClone(hardware), tags: [model], loaded: [], healthy: true, writerMatches: true,
    council: { members: ["cloud", "small"], local_joined: ["small"], local_ai_favorite: "small" },
    models: { small: "phi4-mini" }, custom: [{ id: "small", model: "phi4-mini:latest" }] };
}

test("archive requires an explicit local Windows host and drive, and defaults to preview", () => {
  const args = ["--computer", "Fixture-PC", "--drive", "X:"];
  assert.deepEqual(options(args, "fixture-pc", "win32"), { drive: "X:\\", apply: false });
  assert.equal(options([...args, "--apply"], "fixture-pc", "win32").apply, true);
  assert.throws(() => options([], "fixture-pc", "win32"));
  assert.throws(() => options(args, "other-pc", "win32"));
  assert.throws(() => options(args, "fixture-pc", "linux"));
  for (const bad of ["X:\\folder", "\\\\server", "X:;command", "-X"]) {
    assert.throws(() => options(["--computer", "pc", "--drive", bad], "pc", "win32"));
  }
});

test("only installed RAM plus verified discrete card capacity counts, never free RAM", () => {
  assert.equal(capacity(hardware), 19 * GiB);
  assert.equal(capacity({ ...hardware, ram: 0 }), null);
  assert.equal(capacity({ ...hardware, adapters: ["unidentified GPU"] }), null);
  assert.equal(capacity({ ...hardware, nvidiaMiB: [] }), null);
  assert.equal(capacity({ ...hardware, nvidiaMiB: [3069] }), 19 * GiB);
  const state = fixture();
  state.hardware.freeBytes = 1;
  state.tags[0].size = 19 * GiB;
  assert.deepEqual(candidates(state), []);
  state.tags[0].size = 20 * GiB;
  assert.equal(candidates(state).length, 1);
});

test("a stale writer, busy or unknown peer, active turn, unreadable board or warm model blocks a move", () => {
  const good = fixture();
  assert.equal(idle(good.hive, good.power, now), true);
  for (const change of [
    s => s.hive.local.turns++, s => s.hive.local.commands++, s => s.hive.local.doing_tasks++,
    s => s.hive.local.board_unreadable = true, s => s.hive.local.turn_probe_failed = true,
    s => s.hive.state = "unknown", s => s.hive.peers[0].state = "busy",
    s => s.hive.at_ms -= 60_000, s => s.hive.peers[0].at_ms -= 60_000,
    s => s.writerMatches = false, s => s.healthy = false, s => s.power.cards[0].state = "on",
    s => s.power.at_ms -= 60_000, s => s.power.writer_pid++, s => s.loaded.push({ name: "any" }),
  ]) {
    const state = fixture();
    change(state);
    assert.deepEqual(candidates(state), [], String(change));
  }
});

test("active members, overrides, favorite aliases and uncertain model types are protected", () => {
  for (const change of [
    s => s.custom[0].model = "library/llama3.1:70b", s => s.models.small = "llama3.1:70b",
    s => s.council.local_ai_favorite = "llama3.1:70b", s => s.custom[0].model = "",
    s => s.tags.push({ ...s.tags[0], name: "another:latest" }),
    s => s.tags[0].name = "nomic-embed-text:latest", s => s.tags[0].name = "model:cloud",
    s => s.tags[0].name = "private/model:latest", s => s.tags[0].details.family = "unknown",
    s => s.tags[0].remote_host = "host", s => s.tags[0].details.format = "other",
    s => s.tags[0].digest = "", s => s.tags[0].name = "model:70b & command",
  ]) {
    const state = fixture();
    change(state);
    assert.deepEqual(candidates(state), [], String(change));
  }
});

test("a verified single model layer must itself exceed RAM plus VRAM", () => {
  const model = fixture().tags[0];
  const weights = { mediaType: "application/vnd.ollama.image.model", size: 40 * GiB, digest: "sha256:" + "b".repeat(64) };
  const show = { capabilities: ["completion"], model_info: { "general.architecture": "llama" } };
  function check(layers, info = show, stale = false) {
    const bytes = Buffer.from(JSON.stringify({ schemaVersion: 2, layers }));
    const digest = createHash("sha256").update(bytes).digest("hex");
    return oversized({ ...model, digest: stale ? model.digest : digest }, bytes, info, 19 * GiB);
  }
  assert.equal(check([weights]), true);
  assert.equal(check([weights], show, true), false);
  assert.equal(check([{ ...weights, size: 18 * GiB }, { mediaType: "extra", size: 22 * GiB }]), false);
  assert.equal(check([weights, weights]), false);
  assert.equal(check([weights], { ...show, capabilities: ["embedding"] }), false);
  assert.equal(check([weights], { ...show, model_info: { ...show.model_info, "llama.expert_count": 8 } }), false);
});

test("a live transfer is previewed first and rechecks state and digest just before the CLI call", async () => {
  const steps = [];
  const drive = "X:\\";
  const args = ["model-archive", "move", "llama3.1:70b", drive];
  const run = async (apply, update = () => {}) => {
    steps.length = 0;
    const state = fixture();
    return archivePass({ drive, apply }, {
      scan: () => state,
      proof: async () => true,
      cli: command => { steps.push(command); update(state); },
    });
  };
  assert.equal((await run(false))[0].action, "preview");
  assert.deepEqual(steps, [args]);
  assert.equal((await run(true))[0].action, "archived");
  assert.deepEqual(steps, [args, [...args, "--apply"]]);
  for (const change of [s => s.loaded.push({}), s => s.hive.state = "busy", s => s.healthy = false,
    s => s.custom[0].model = "llama3.1:70b", s => s.tags = [{ ...s.tags[0], digest: "c".repeat(64) }]]) {
    assert.deepEqual(await run(true, change), []);
    assert.deepEqual(steps, [args]);
  }
});
