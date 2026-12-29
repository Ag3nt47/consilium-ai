#!/usr/bin/env node
// Plan a layer split of one GGUF model over any mix of computers and GPUs.
// It only does arithmetic on the numbers it is given: it starts nothing and predicts no speed.
//
// node scripts/hive-plan.mjs --plan plan.json
// {
//   "layers": 40,             transformer layers
//   "layerMiB": 281,          weights of one layer
//   "outputMiB": 400,         output layer (placed on the last device, or on the host)
//   "hostMiB": 350,           weights that always stay on the inference host (token embedding)
//   "contextMiBPerLayer": 4,  KV cache of one layer at the chosen context
//   "host": { "name": "PC", "freeMiB": 8000, "reserveMiB": 1024 },
//   "devices": [              in order of preference, fastest first
//     { "name": "PC GPU", "device": "Vulkan0", "freeMiB": 2900, "reserveMiB": 900 },
//     { "name": "Mac", "device": "RPC0", "endpoint": "127.0.0.1:50054", "freeMiB": 2600, "reserveMiB": 700 }
//   ]
// }
// A table read lazily from disk (llama.cpp --lazy-mode) must be left out of the sizes.
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

function amount(value, label, minimum = 0) {
  if (typeof value !== "number" || !Number.isFinite(value) || value < minimum) {
    throw new Error(`${label} must be a number of at least ${minimum}.`);
  }
  return value;
}

function room(entry, label) {
  if (!entry || typeof entry.name !== "string" || !entry.name.trim()) throw new Error(`${label} needs a name.`);
  return Math.max(0, amount(entry.freeMiB, `${label}.freeMiB`) - amount(entry.reserveMiB, `${label}.reserveMiB`));
}

export function planHive(input) {
  const layers = amount(input.layers, "layers", 1);
  if (!Number.isInteger(layers)) throw new Error("layers must be a whole number.");
  const perLayer = amount(input.layerMiB, "layerMiB", 1) + amount(input.contextMiBPerLayer ?? 0, "contextMiBPerLayer");
  const output = amount(input.outputMiB ?? 0, "outputMiB");
  const fixed = amount(input.hostMiB ?? 0, "hostMiB");
  const hostRoom = room(input.host, "host");
  if (!Array.isArray(input.devices ?? [])) throw new Error("devices must be a list.");
  const devices = (input.devices ?? []).map((entry, index) => {
    const label = `devices[${index}]`;
    if (!/^[A-Za-z]+\d+$/.test(entry?.device ?? "")) throw new Error(`${label}.device must be a llama.cpp device name such as Vulkan0 or RPC0.`);
    const remote = /^RPC\d+$/.test(entry.device);
    if (remote !== Boolean(entry.endpoint)) throw new Error(`${label} needs an endpoint exactly when it is an RPC device.`);
    if (remote && !/^[\w.-]+:\d{1,5}$/.test(entry.endpoint)) throw new Error(`${label}.endpoint must be host:port.`);
    return { ...entry, remote, room: room(entry, label), layers: 0, output: false };
  });
  for (const field of ["device", "name"]) {
    if (new Set(devices.map((entry) => entry[field])).size !== devices.length) throw new Error(`Each device needs a distinct ${field}.`);
  }
  // llama.cpp numbers RPC devices in --rpc order, so the names have to match that order.
  const workers = devices.filter((entry) => entry.remote).sort((a, b) => a.device.slice(3) - b.device.slice(3));
  if (workers.some((entry, index) => entry.device !== `RPC${index}`)) throw new Error("RPC devices must be numbered from RPC0 without gaps.");

  // Local GPUs take all they can hold. Remote layers were slower than local ones in our
  // measurements, so another computer only receives what the host cannot keep in memory.
  let left = layers;
  let outputLeft = output;
  const local = devices.filter((entry) => !entry.remote);
  const place = (entry, wanted) => {
    const count = Math.max(0, Math.min(left, wanted, Math.floor((entry.room - (entry.output ? output : 0)) / perLayer)));
    entry.layers = count;
    left -= count;
  };
  const shortLayers = () => Math.ceil(Math.max(0, fixed + outputLeft + left * perLayer - hostRoom) / perLayer);
  // The output layer follows the last offloaded layer, so it belongs to the first choice that can hold it.
  const holder = [...local, ...(shortLayers() ? devices.filter((entry) => entry.remote) : [])]
    .find((entry) => entry.room >= output + perLayer);
  if (holder) { holder.output = true; outputLeft = 0; }
  for (const entry of local) place(entry, left);
  for (const entry of devices.filter((item) => item.remote)) {
    place(entry, entry.output ? Math.max(1, shortLayers()) : shortLayers());
  }
  const used = devices.filter((entry) => entry.layers > 0);
  const ordered = [...used.filter((entry) => !entry.output), ...used.filter((entry) => entry.output)];
  const hostNeed = fixed + outputLeft + left * perLayer;
  const shortfall = Math.max(0, Math.ceil(hostNeed - hostRoom));
  const split = ordered.map((entry) => entry.layers + (entry.output ? 1 : 0));
  // Every worker is listed, used or not, so that RPC names keep their numbers.
  const args = used.length ? [
    ...(workers.length ? ["--rpc", workers.map((entry) => entry.endpoint).join(",")] : []),
    "--device", ordered.map((entry) => entry.device).join(","),
    "--split-mode", "layer",
    "--tensor-split", split.join(","),
    "--n-gpu-layers", String(split.reduce((sum, count) => sum + count, 0)),
    "--fit", "off",
  ] : ["--n-gpu-layers", "0", "--fit", "off"];
  return {
    fits: shortfall === 0,
    shortfallMiB: shortfall,
    placement: [
      { name: input.host.name, layers: left, output: outputLeft > 0, needMiB: Math.ceil(hostNeed), roomMiB: Math.floor(hostRoom) },
      ...devices.map((entry) => ({
        name: entry.name, layers: entry.layers, output: entry.output && entry.layers > 0,
        needMiB: Math.ceil(entry.layers * perLayer + (entry.output && entry.layers ? output : 0)), roomMiB: Math.floor(entry.room),
      })),
    ],
    args,
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const { values } = parseArgs({ options: { plan: { type: "string" }, json: { type: "boolean" } } });
    if (!values.plan) throw new Error("Usage: node scripts/hive-plan.mjs --plan plan.json [--json]");
    const result = planHive(JSON.parse(readFileSync(values.plan, "utf8").replace(/^\uFEFF/, "")));
    if (values.json) console.log(JSON.stringify(result, null, 2));
    else {
      for (const row of result.placement) console.log(`${row.name}: ${row.layers} layers${row.output ? " + output" : ""}, ${row.needMiB} of ${row.roomMiB} MiB`);
      console.log(result.fits ? "Fits in memory." : `Short by ${result.shortfallMiB} MiB: the host will keep re-reading weights from disk.`);
      console.log(result.args.join(" "));
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
