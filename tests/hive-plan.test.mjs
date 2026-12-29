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

test("several workers share the remainder without connecting to unused endpoints", () => {
  const result = plan({ devices: [worker(0, 150), worker(1, 700), worker(2, 900)] });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [8, 0, 4, 8]);
  assert.equal(result.args[1], "127.0.0.1:50055,127.0.0.1:50056");
  assert.equal(result.args[3], "RPC1,RPC0");
  assert.equal(result.args[7], "8,5");
});

test("devices on the same endpoint share a registration and keep their relative numbering", () => {
  const used = worker(2, 800);
  const result = plan({ layers: 13, devices: [worker(0, 100), { ...worker(1, 100), endpoint: used.endpoint }, used] });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [8, 0, 0, 5]);
  assert.equal(result.args[1], used.endpoint);
  assert.equal(result.args[3], "RPC1");
});

test("a local GPU can run a fit without contacting any remote endpoint", () => {
  const result = plan({ devices: [{ ...gpu, freeMiB: 1700 }, worker(0, 900)] });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [7, 13, 0]);
  assert.deepEqual(result.args.slice(0, 2), ["--device", "Vulkan0"]);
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

test("another device order is used when the preferred one does not fit", () => {
  const result = planHive({
    layers: 3, layerMiB: [100, 300, 100], outputMiB: 100, hostMiB: 100, host: { name: "Host", freeMiB: 200, reserveMiB: 0 },
    devices: [worker(0, 410), worker(1, 310)],
  });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [1, 1, 1]);
  assert.deepEqual(result.placement.map((row) => row.output), [false, false, true]);
  assert.equal(result.args[1], "127.0.0.1:50054,127.0.0.1:50055");
  assert.equal(result.args[3], "RPC0,RPC1");
  assert.equal(result.args[7], "1,2");
});

test("a mix is called too small only when no device order fits", () => {
  let seed = 7;
  const pick = (low, high) => { seed = (seed * 48271) % 2147483647; return low + (seed % (high - low + 1)); };
  // The fewest layers left for the host, trying every order by hand.
  const fewest = (left, rooms, sizes, output) => {
    let best = left;
    rooms.forEach((space, index) => {
      if (space < output) return;
      let next = left;
      for (let used = output; next > 0 && used + sizes[next - 1] <= space; next -= 1) used += sizes[next - 1];
      best = Math.min(best, fewest(next, rooms.toSpliced(index, 1), sizes, 0));
    });
    return best;
  };
  const sum = (sizes) => sizes.reduce((total, size) => total + size, 0);
  const seen = { true: 0, false: 0 };
  for (let round = 0; round < 500; round += 1) {
    const layerMiB = Array.from({ length: pick(1, 7) }, () => pick(1, 9));
    const outputMiB = pick(1, 6);
    const rooms = Array.from({ length: pick(1, 4) }, () => pick(0, 16));
    const hostMiB = pick(0, 20);
    const result = planHive({
      layers: layerMiB.length, layerMiB, outputMiB, host: { name: "Host", freeMiB: hostMiB, reserveMiB: 0 },
      devices: rooms.map((space, index) => index % 2 ? worker((index - 1) / 2, space + 100) : { name: `GPU ${index}`, device: `Vulkan${index}`, freeMiB: space, reserveMiB: 0 }),
    });
    const possible = outputMiB + sum(layerMiB) <= hostMiB
      || (rooms.some((space) => space >= outputMiB) && sum(layerMiB.slice(0, fewest(layerMiB.length, rooms, layerMiB, outputMiB))) <= hostMiB);
    assert.equal(result.fits, possible, JSON.stringify({ layerMiB, outputMiB, rooms, hostMiB }));
    assert.equal(sum(layers(result)), layerMiB.length);
    for (const row of result.placement.slice(1)) assert.ok(row.needMiB <= row.roomMiB);
    seen[possible] += 1;
  }
  assert.ok(seen.true > 50 && seen.false > 50, JSON.stringify(seen));
});

test("experts can stay on the host while the GPU runs their layers", () => {
  const changes = { layers: 10, layerMiB: 100, expertMiB: 80, outputMiB: 50, hostMiB: 50, expertsOnHost: true };
  const small = { ...gpu, freeMiB: 460 };
  // The GPU has 260: output 50 + 20 for each of 8 layers. The worker takes the first 2 whole layers.
  const result = plan({ ...changes, host: { name: "Host", freeMiB: 700, reserveMiB: 0 }, devices: [small, worker(0, 400)] });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [0, 8, 2]);
  assert.deepEqual(result.placement.map((row) => row.needMiB), [690, 210, 200]);
  assert.deepEqual(result.args.slice(2), ["--device", "RPC0,Vulkan0", "--split-mode", "layer", "--tensor-split", "2,9", "--n-gpu-layers", "11", "--fit", "off",
    "--override-tensor", "blk\\.(2|3|4|5|6|7|8|9)\\.ffn_(gate|down|up)_exps\\.weight=CPU", "--no-op-offload"]);
  // Spare GPU room takes the experts of the last layers, and then no worker is needed.
  const roomy = plan({ ...changes, host: { name: "Host", freeMiB: 700, reserveMiB: 0 }, devices: [{ ...gpu, freeMiB: 620 }, worker(0, 400)] });
  assert.deepEqual(layers(roomy), [0, 10, 0]);
  assert.equal(roomy.expertLayersOnHost, 8);
  assert.equal(plan({ ...changes, devices: [small], host: { name: "Host", freeMiB: 700, reserveMiB: 0 } }).shortfallMiB, 150);
  // Layers a small GPU has no room for stay whole on the host when there is no other computer.
  const alone = plan({ ...changes, devices: [{ ...gpu, freeMiB: 400 }], host: { name: "Host", freeMiB: 910, reserveMiB: 0 } });
  assert.equal(alone.fits, true);
  assert.deepEqual(layers(alone), [3, 7]);
  assert.deepEqual(alone.placement.map((row) => row.needMiB), [910, 190]);
  assert.deepEqual(alone.args.slice(0, 11), ["--device", "Vulkan0", "--split-mode", "layer", "--tensor-split", "8", "--n-gpu-layers", "8", "--fit", "off", "--override-tensor"]);
  assert.match(alone.args[11], /^blk\\\.\(3\|4\|5\|6\|7\|8\|9\)/);
  assert.throws(() => plan({ ...changes, devices: [worker(0, 400)] }), /No local GPU/);
  assert.throws(() => plan({ ...changes, expertMiB: 0, devices: [gpu] }), /no experts/);
});

test("expert placement can use a later GPU and a different worker order", () => {
  const result = plan({
    layers: 3, layerMiB: [100, 300, 100], expertMiB: [80, 240, 80], outputMiB: 100,
    host: { name: "Host", freeMiB: 180, reserveMiB: 0 }, expertsOnHost: true,
    devices: [
      { ...gpu, freeMiB: 290 }, { ...gpu, name: "Second GPU", device: "Vulkan1", freeMiB: 350 },
      worker(0, 400), worker(1, 200),
    ],
  });
  assert.equal(result.fits, true);
  assert.deepEqual(layers(result), [0, 0, 1, 1, 1]);
  assert.deepEqual(result.placement.map((row) => row.needMiB), [180, 0, 120, 300, 100]);
  assert.deepEqual(result.args.slice(0, 10), ["--rpc", "127.0.0.1:50054,127.0.0.1:50055",
    "--device", "RPC1,RPC0,Vulkan1", "--split-mode", "layer", "--tensor-split", "1,1,2", "--n-gpu-layers", "4"]);
});

test("args stream the excluded lookup table while keeping selected experts on the host", () => {
  const lazyMiB = 10_000;
  const lazyArgs = ["--load-mode", "mmap", "--lazy-mode", "on", "--override-tensor"];
  assert.deepEqual(plan({ lazyMiB }).args.slice(-6), [...lazyArgs, "per_layer_token_embd=CPU"]);
  const result = plan({
    layers: 10, expertMiB: 80, lazyMiB, expertsOnHost: true, devices: [{ ...gpu, freeMiB: 570 }, worker(0, 500)],
  });
  assert.equal(result.fits, true);
  assert.deepEqual(result.args.slice(-7), [
    ...lazyArgs, "per_layer_token_embd=CPU,blk\\.(2|3|4|5|6|7|8|9)\\.ffn_(gate|down|up)_exps\\.weight=CPU", "--no-op-offload",
  ]);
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
    const bytes = gguf([["token_embd.weight", 2 * MiB], ["blk.0.a", MiB], ["blk.1.a", MiB], ["blk.1.ffn_up_exps.weight", MiB], ["per_layer_token_embd.weight", 4 * MiB], ["output.weight", 3 * MiB]]);
    writeFileSync(file, bytes);
    assert.deepEqual(readGgufSizes(file), { layers: 2, layerMiB: [1, 2], expertMiB: [0, 1], outputMiB: 3, hostMiB: 2, lazyMiB: 4 });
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
