import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { planHive, readGgufSizes } from "../scripts/hive-plan.mjs";

const gpu = { name: "GPU", device: "Vulkan0", freeMiB: 1500, reserveMiB: 200 };
const worker = (index, freeMiB) => ({ name: `Worker ${index}`, device: `RPC${index}`, endpoint: `127.0.0.1:${50054 + index}`, freeMiB, reserveMiB: 100 });
const plan = (changes) => planHive({
  layers: 20, layerMiB: 100, outputMiB: 200, hostMiB: 100, host: { name: "Host", freeMiB: 1100, reserveMiB: 200 }, devices: [], ...changes,
});
const layers = (result) => result.placement.map((row) => row.layers);

test("neither computer fits the model alone but the mix does", () => {
  assert.equal(plan({}).fits, false);
  assert.equal(plan({ devices: [gpu] }).fits, false);
  const result = plan({ devices: [gpu, worker(0, 500)] });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [8, 11, 1]);
  assert.deepEqual(result.args, ["--rpc", "127.0.0.1:50054", "--device", "RPC0,Vulkan0", "--split-mode", "layer",
    "--tensor-split", "1,12", "--n-gpu-layers", "13", "--fit", "off"]);
});

test("a remote computer is left idle when the host can hold the model", () => {
  const result = plan({ host: { name: "Host", freeMiB: 9000, reserveMiB: 1000 }, devices: [worker(0, 5000)] });
  assert.deepEqual(layers(result), [20, 0]);
  assert.deepEqual(result.args, ["--n-gpu-layers", "0", "--fit", "off"]);
});

test("several workers share the remainder, and unused workers keep RPC numbering", () => {
  const result = plan({ devices: [worker(0, 150), worker(1, 700), worker(2, 900)] });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [8, 0, 4, 8]);
  assert.equal(result.args[1], "127.0.0.1:50054,127.0.0.1:50055,127.0.0.1:50056");
  assert.equal(result.args[3], "RPC2,RPC1");
  assert.equal(result.args[7], "8,5");
});

test("a shortfall is reported and no device is overfilled", () => {
  const result = plan({ layers: 60, devices: [gpu, worker(0, 500)] });
  assert.equal(result.fits, false);
  assert.ok(result.shortfallMiB > 0);
  for (const row of result.placement.slice(1)) assert.ok(row.needMiB <= row.roomMiB);
  assert.equal(layers(result).reduce((sum, count) => sum + count), 60);
});

test("context memory counts against every device", () => {
  assert.equal(plan({ contextMiBPerLayer: 50, devices: [gpu, worker(0, 500)] }).fits, false);
});

test("bad inventories are refused", () => {
  assert.throws(() => plan({ layers: 1.5 }), /whole number/);
  assert.throws(() => plan({ devices: [{ ...gpu, freeMiB: NaN }] }), /freeMiB/);
  assert.throws(() => plan({ devices: [gpu, gpu] }), /distinct/);
  assert.throws(() => plan({ devices: [worker(1, 500)] }), /RPC0/);
  assert.throws(() => plan({ devices: [{ ...worker(0, 500), endpoint: undefined }] }), /endpoint/);
});

test("uneven layers are placed by their real sizes, from the end of the model", () => {
  const layerMiB = [...Array(16).fill(50), 300, 300, 300, 300];
  const result = plan({ layerMiB, host: { name: "Host", freeMiB: 1700, reserveMiB: 0 }, devices: [gpu] });
  // The average layer is 100 MiB, which would wrongly promise the GPU 11 of these.
  assert.deepEqual(layers(result), [17, 3]);
  assert.equal(result.placement[1].needMiB, 1100);
  assert.throws(() => plan({ layerMiB: [100] }), /each layer/);
});

test("a remote computer that holds the output takes only the layers the host cannot", () => {
  const result = plan({ host: { name: "Host", freeMiB: 1900, reserveMiB: 0 }, devices: [worker(0, 1000)] });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [18, 2]);
  assert.equal(result.args[7], "3");
  // llama.cpp always offloads the output layer first, so a device too small for it cannot be used alone.
  assert.deepEqual(plan({ devices: [worker(0, 250)] }).args, ["--n-gpu-layers", "0", "--fit", "off"]);
});

function gguf(tensors) {
  const u32 = (value) => { const bytes = Buffer.alloc(4); bytes.writeUInt32LE(value); return bytes; };
  const u64 = (value) => { const bytes = Buffer.alloc(8); bytes.writeBigUInt64LE(BigInt(value)); return bytes; };
  const text = (value) => Buffer.concat([u64(value.length), Buffer.from(value)]);
  let offset = 0;
  const rows = tensors.map(([name, size]) => {
    const row = Buffer.concat([text(name), u32(1), u64(size), u32(24), u64(offset)]);
    offset += size;
    return row;
  });
  const header = Buffer.concat([Buffer.from("GGUF"), u32(3), u64(tensors.length), u64(2),
    text("general.alignment"), u32(4), u32(64), text("tokenizer.ggml.tokens"), u32(9), u32(8), u64(2), text("a"), text("bc"), ...rows]);
  return Buffer.concat([header, Buffer.alloc((64 - header.length % 64) % 64), Buffer.alloc(offset)]);
}

test("sizes are read from a GGUF header, with the lazy table kept apart", () => {
  const folder = mkdtempSync(join(tmpdir(), "hive-plan-"));
  const file = join(folder, "model.gguf");
  const MiB = 1024 * 1024;
  try {
    const bytes = gguf([["token_embd.weight", 2 * MiB], ["blk.0.a", MiB], ["blk.1.a", MiB], ["blk.1.b", MiB], ["per_layer_token_embd.weight", 4 * MiB], ["output.weight", 3 * MiB]]);
    writeFileSync(file, bytes);
    assert.deepEqual(readGgufSizes(file), { layers: 2, layerMiB: [1, 2], outputMiB: 3, hostMiB: 2, lazyMiB: 4 });
    writeFileSync(file, gguf([["token_embd.weight", 2 * MiB], ["blk.0.a", MiB]]));
    assert.equal(readGgufSizes(file).outputMiB, 2);
    writeFileSync(file, bytes.subarray(0, 90));
    assert.throws(() => readGgufSizes(file), /incomplete/);
    writeFileSync(file, "not a model");
    assert.throws(() => readGgufSizes(file), /not a GGUF/);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
