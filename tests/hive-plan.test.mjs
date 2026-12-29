import assert from "node:assert/strict";
import test from "node:test";
import { planHive } from "../scripts/hive-plan.mjs";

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
