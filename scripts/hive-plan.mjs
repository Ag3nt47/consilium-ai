#!/usr/bin/env node
// Plan a layer split of one GGUF model over any mix of computers and GPUs.
// It only does arithmetic on the numbers it is given: it starts nothing and predicts no speed.
//
// node scripts/hive-plan.mjs --plan plan.json [--model model.gguf] [--experts-on-host]
// --model reads the sizes below from the GGUF header, so only free memory has to be measured.
// {
//   "layers": 40,             transformer layers
//   "layerMiB": 281,          weights of one layer, or a list with the weights of each layer
//   "expertMiB": 240,         the part of layerMiB that is mixture-of-experts weights (only for --experts-on-host)
//   "outputMiB": 400,         output layer (placed on the last device, or on the host)
//   "hostMiB": 350,           weights that always stay on the inference host (token embedding)
//   "lazyMiB": 0,            per-layer token embeddings to stream from the host's model file
//   "contextMiBPerLayer": 4,  KV cache of one layer at the chosen context
//   "host": { "name": "PC", "freeMiB": 8000, "reserveMiB": 1024, "diskReadMs": 24 },
//   "devices": [              in order of preference, fastest first (reordered only if that order does not fit)
//     { "name": "PC GPU", "device": "Vulkan0", "freeMiB": 2900, "reserveMiB": 900 },
//     { "name": "Mac", "device": "RPC0", "endpoint": "127.0.0.1:50054", "freeMiB": 2600, "reserveMiB": 700 }
//   ]
// }
// diskReadMs is optional: the measured time of one cold random read from the disk that holds the model.
// --experts-on-host is a second kind of split for mixture-of-experts models: see planExpertsOnHost.
// A table read lazily from disk (llama.cpp --lazy-mode) must be left out of the sizes. --model leaves
// out per_layer_token_embd and reports its size as lazyMiB.
import { closeSync, fstatSync, openSync, readFileSync, readSync } from "node:fs";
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

const MIB = 1024 * 1024;
const EXPERT_TENSOR = /\.ffn_(gate|down|up)_exps\.weight$/;
const SCALAR_BYTES = { 0: 1, 1: 1, 2: 2, 3: 2, 4: 4, 5: 4, 6: 4, 7: 1, 10: 8, 11: 8, 12: 8 };

/** Tensor sizes by layer, from the header of a single-file GGUF. The weights are not read. */
export function readGgufSizes(path) {
  const file = openSync(path, "r");
  try {
    const total = fstatSync(file).size;
    let chunk = Buffer.alloc(0);
    let chunkAt = 0;
    let at = 0;
    const take = (count) => {
      if (!Number.isSafeInteger(count) || count < 0 || at + count > total) throw new Error("The GGUF header is incomplete or damaged.");
      if (at < chunkAt || at + count > chunkAt + chunk.length) {
        chunk = Buffer.alloc(Math.min(total - at, Math.max(count, MIB)));
        chunkAt = at;
        for (let filled = 0; filled < chunk.length;) {
          const got = readSync(file, chunk, filled, chunk.length - filled, at + filled);
          if (!got) throw new Error("The GGUF header is incomplete or damaged.");
          filled += got;
        }
      }
      const bytes = chunk.subarray(at - chunkAt, at - chunkAt + count);
      at += count;
      return bytes;
    };
    const u32 = () => take(4).readUInt32LE();
    const u64 = () => Number(take(8).readBigUInt64LE());
    const text = () => take(u64()).toString("utf8");
    const skip = (type) => {
      if (type === 8) take(u64());
      else if (type === 9) {
        const inner = u32();
        const count = u64();
        if (SCALAR_BYTES[inner]) take(count * SCALAR_BYTES[inner]);
        else for (let index = 0; index < count; index += 1) skip(inner);
      } else if (SCALAR_BYTES[type]) take(SCALAR_BYTES[type]);
      else throw new Error(`Unknown GGUF value type ${type}.`);
    };
    if (take(4).toString("latin1") !== "GGUF") throw new Error("This is not a GGUF file.");
    const version = u32();
    if (version !== 2 && version !== 3) throw new Error(`GGUF version ${version} is not supported.`);
    const tensorCount = u64();
    const valueCount = u64();
    let alignment = 32;
    for (let index = 0; index < valueCount; index += 1) {
      const key = text();
      const type = u32();
      if (key === "general.alignment" && type === 4) alignment = u32();
      else if (key === "split.count" && type === 2) {
        if (take(2).readUInt16LE() > 1) throw new Error("Split GGUF files are not supported. Merge the parts first.");
      } else skip(type);
    }
    const tensors = [];
    for (let index = 0; index < tensorCount; index += 1) {
      const name = text();
      take(u32() * 8 + 4);
      tensors.push({ name, offset: u64() });
    }
    if (!alignment) throw new Error("The GGUF header is incomplete or damaged.");
    const dataBytes = total - Math.ceil(at / alignment) * alignment;
    tensors.sort((a, b) => a.offset - b.offset);
    const layerMiB = [];
    const expertMiB = [];
    let outputMiB = 0;
    let hostMiB = 0;
    let lazyMiB = 0;
    tensors.forEach(({ name, offset }, index) => {
      const size = ((tensors[index + 1]?.offset ?? dataBytes) - offset) / MIB;
      if (size < 0) throw new Error("The GGUF file is shorter than its header says.");
      const layer = /^blk\.(\d+)\./.exec(name);
      if (layer) {
        layerMiB[Number(layer[1])] = (layerMiB[Number(layer[1])] ?? 0) + size;
        if (EXPERT_TENSOR.test(name)) expertMiB[Number(layer[1])] = (expertMiB[Number(layer[1])] ?? 0) + size;
      }
      else if (name.startsWith("output")) outputMiB += size;
      else if (name.startsWith("per_layer_token_embd")) lazyMiB += size;
      else hostMiB += size;
    });
    // Without its own output matrix, a model reuses the token embedding, and the output device needs a copy.
    if (!tensors.some(({ name }) => name === "output.weight")) outputMiB += hostMiB;
    return { layers: layerMiB.length, layerMiB: Array.from(layerMiB, (size) => size ?? 0), expertMiB: Array.from(layerMiB, (_, index) => expertMiB[index] ?? 0), outputMiB, hostMiB, lazyMiB };
  } finally {
    closeSync(file);
  }
}

/**
 * The best placement over every device order, for when the preferred order does not fit.
 * Uneven layers can fit in one order and not in another. For each set of devices only the order that
 * reaches furthest into the model is kept: any run that starts there can end at least as far along.
 */
function searchOrders(devices, { layers, before, output, fixed, hostRoom }) {
  if (devices.length > 16) throw new Error("llama.cpp uses at most 16 devices.");
  const reach = Array(1 << devices.length);
  reach[0] = { left: layers, order: [] };
  let best;
  for (let used = 0; used < reach.length; used += 1) {
    const state = reach[used];
    if (!state) continue;
    devices.forEach((entry, index) => {
      if (used & (1 << index)) return;
      const space = entry.room - (used ? 0 : output);
      let left = state.left;
      while (left > 0 && before[state.left] - before[left - 1] <= space) left -= 1;
      // The first device may hold the output layer alone. Any other needs a layer to be worth using.
      if (space < 0 || (used && left === state.left)) return;
      const next = used | (1 << index);
      if (!reach[next] || left < reach[next].left) reach[next] = { left, order: [...state.order, { entry, end: state.left, left }] };
    });
    if (!used) continue;
    const runs = state.order.map((run) => ({ ...run }));
    const last = runs.at(-1);
    // Give the host back whatever it can hold instead of another computer.
    while (last.entry.remote && last.left < last.end && fixed + before[last.left + 1] <= hostRoom) last.left += 1;
    const hostNeed = fixed + before[last.left];
    const remoteLayers = runs.reduce((sum, run) => sum + (run.entry.remote ? run.end - run.left : 0), 0);
    const score = [Math.max(0, hostNeed - hostRoom), remoteLayers, runs.length];
    const differs = best ? score.findIndex((value, index) => value !== best.score[index]) : 0;
    if (differs >= 0 && (!best || score[differs] < best.score[differs])) best = { score, runs, hostNeed, left: last.left };
  }
  if (!best) return undefined;
  const holder = best.runs[0].entry;
  const taken = new Map(best.runs.filter((run) => run.entry === holder || run.end > run.left).map(({ entry, end, left }) => [
    entry, { layers: end - left, needMiB: before[end] - before[left] + (entry === holder ? output : 0) },
  ]));
  return { holder, left: best.left, taken, hostNeed: best.hostNeed };
}

/**
 * One GPU runs the final layers and the output. The experts that exceed its budget stay on the host.
 * Earlier layers stay whole on the host or run on workers. Returns undefined when this GPU cannot
 * fit the output and the final layer's non-expert weights with their context memory.
 */
function planExpertsOnHost({ layers, before, experts, output, fixed, hostRoom, gpu, remotes }) {
  let best;
  const workerRoom = remotes.reduce((sum, entry) => sum + entry.room, 0);
  // The fewest layers on other computers come first, then the fewest whole layers on the host.
  const splits = Array.from({ length: remotes.length ? layers : 1 }, (_, away) => Array.from({ length: layers - away }, (__, whole) => ({ whole, first: whole + away }))).flat();
  for (const { whole, first } of splits) {
    if (before[first] - before[whole] > workerRoom) continue;
    const kept = experts.slice(first).reduce((sum, size) => sum + size, 0);
    let hostNeed = fixed + before[whole] + kept;
    let gpuNeed = output + before[layers] - before[first] - kept;
    if (gpuNeed > gpu.room) continue;
    let end = layers;
    while (end > first && gpuNeed + experts[end - 1] <= gpu.room) {
      end -= 1;
      gpuNeed += experts[end];
      hostNeed -= experts[end];
    }
    if (best && hostNeed >= best.hostNeed) continue;

    // Layers from `whole` to `first` go to the other computers, preferably in inventory order.
    let taken = new Map();
    let placed = whole;
    for (const entry of remotes) {
      const start = placed;
      while (placed < first && before[placed + 1] - before[start] <= entry.room) placed += 1;
      if (placed > start) taken.set(entry, { layers: placed - start, needMiB: before[placed] - before[start] });
    }
    if (placed < first) {
      if (remotes.length < 2) continue;
      // The host and GPU have already been sized. Workers must fit the entire middle range.
      const other = searchOrders(remotes, {
        layers: first - whole, before: before.slice(whole, first + 1).map((size) => size - before[whole]),
        output: 0, fixed: 0, hostRoom: 0,
      });
      if (other?.left !== 0) continue;
      taken = new Map([...other.taken].reverse().filter(([, run]) => run.layers > 0));
    }
    taken.set(gpu, { layers: layers - first, needMiB: gpuNeed });
    best = { holder: gpu, left: whole, taken, order: [...taken.keys()], hostNeed, expertLayers: Array.from({ length: end - first }, (_, index) => first + index) };
    if (hostNeed <= hostRoom) break;
  }
  return best;
}

export function planHive(input) {
  const layers = amount(input.layers, "layers", 1);
  if (!Number.isInteger(layers)) throw new Error("layers must be a whole number.");
  const context = amount(input.contextMiBPerLayer ?? 0, "contextMiBPerLayer");
  const weights = Array.isArray(input.layerMiB) ? input.layerMiB : Array(layers).fill(input.layerMiB);
  if (weights.length !== layers) throw new Error("layerMiB must list one size for each layer.");
  // before[n] is the memory of the first n layers.
  const before = [0];
  for (const size of weights) before.push(before.at(-1) + amount(size, "layerMiB", Number.MIN_VALUE) + context);
  const output = amount(input.outputMiB ?? 0, "outputMiB");
  const fixed = amount(input.hostMiB ?? 0, "hostMiB");
  const lazy = amount(input.lazyMiB ?? 0, "lazyMiB");
  const hostRoom = room(input.host, "host");
  if (!Array.isArray(input.devices ?? [])) throw new Error("devices must be a list.");
  const devices = (input.devices ?? []).map((entry, index) => {
    const label = `devices[${index}]`;
    if (!/^[A-Za-z]+\d+$/.test(entry?.device ?? "")) throw new Error(`${label}.device must be a llama.cpp device name such as Vulkan0 or RPC0.`);
    const remote = /^RPC\d+$/.test(entry.device);
    if (remote !== Boolean(entry.endpoint)) throw new Error(`${label} needs an endpoint exactly when it is an RPC device.`);
    if (remote && !/^[\w.-]+:\d{1,5}$/.test(entry.endpoint)) throw new Error(`${label}.endpoint must be host:port.`);
    return { ...entry, remote, room: room(entry, label) };
  });
  for (const field of ["device", "name"]) {
    if (new Set(devices.map((entry) => entry[field])).size !== devices.length) throw new Error(`Each device needs a distinct ${field}.`);
  }
  // RPC names identify the devices in the full inventory before endpoints are filtered.
  const workers = devices.filter((entry) => entry.remote).sort((a, b) => a.device.slice(3) - b.device.slice(3));
  if (workers.some((entry, index) => entry.device !== `RPC${index}`)) throw new Error("RPC devices must be numbered from RPC0 without gaps.");

  // llama.cpp offloads the last layers and gives each device one consecutive run of them, so devices
  // are filled from the end of the model. The first one filled always holds the output layer too,
  // so nothing can be offloaded unless one device has room for it.
  // Local GPUs take all they can hold. Remote layers were slower than local ones in our
  // measurements, so another computer only receives what the host cannot keep in memory.
  const local = devices.filter((entry) => !entry.remote);
  const remotes = devices.filter((entry) => entry.remote);
  const fill = (holder, holderLimit) => {
    let left = layers;
    const hostNeed = () => fixed + (holder ? 0 : output) + before[left];
    const taken = new Map();
    for (const entry of holder ? new Set([holder, ...local, ...remotes]) : []) {
      const end = left;
      const space = entry.room - (entry === holder ? output : 0);
      while (left > 0 && before[end] - before[left - 1] <= space
        && (entry === holder && entry.remote ? end - left < holderLimit : !entry.remote || hostNeed() > hostRoom)) left -= 1;
      if (end > left) taken.set(entry, { layers: end - left, needMiB: before[end] - before[left] + (entry === holder ? output : 0) });
    }
    return { left, taken, hostNeed: hostNeed() };
  };
  const placeExperts = () => {
    const experts = Array.isArray(input.expertMiB) ? input.expertMiB : Array(layers).fill(input.expertMiB ?? 0);
    if (experts.length !== layers) throw new Error("expertMiB must list one size for each layer.");
    experts.forEach((size, index) => {
      if (amount(size, "expertMiB") > weights[index]) throw new Error("expertMiB cannot be larger than layerMiB.");
    });
    if (!experts.some((size) => size > 0)) throw new Error("This model has no experts to keep on the host.");
    let best;
    for (const gpu of local) {
      const placed = planExpertsOnHost({ layers, before, experts, output, fixed, hostRoom, gpu, remotes });
      if (!placed) continue;
      if (placed.hostNeed <= hostRoom) return placed;
      if (!best || placed.hostNeed < best.hostNeed) best = placed;
    }
    if (!best) throw new Error("No local GPU has room for its part of this model with the experts on the host.");
    return best;
  };
  const canHold = (entry) => entry.room >= output + before[layers] - before[layers - 1];
  let holder = local.find(canHold);
  let result = fill(holder);
  if (!holder && result.hostNeed > hostRoom && (holder = remotes.find(canHold))) {
    // A remote computer that holds the output still takes as few layers as will do.
    for (let limit = 1; limit <= layers; limit += 1) {
      result = fill(holder, limit);
      if (result.hostNeed <= hostRoom) break;
    }
  }
  if (result.hostNeed > hostRoom && devices.length) {
    const other = searchOrders(devices, { layers, before, output, fixed, hostRoom });
    if (other && other.hostNeed < result.hostNeed) ({ holder, ...result } = other);
  }
  if (input.expertsOnHost) ({ holder, ...result } = placeExperts());
  const { left, taken, hostNeed, expertLayers = [] } = result;
  const ordered = result.order ?? [...taken.keys()].reverse();
  const shortfall = Math.max(0, Math.ceil(hostNeed - hostRoom));
  const split = ordered.map((entry) => taken.get(entry).layers + (entry === holder ? 1 : 0));
  // Connect only to endpoints that have work. Each endpoint registers all its devices,
  // so an unused device on an active endpoint still counts toward the RPC numbering.
  const activeEndpoints = new Set(ordered.filter((entry) => entry.remote).map((entry) => entry.endpoint));
  const endpoints = [...new Set(workers.map((entry) => entry.endpoint))].filter((endpoint) => activeEndpoints.has(endpoint));
  const registered = endpoints.flatMap((endpoint) => workers.filter((entry) => entry.endpoint === endpoint));
  const deviceNames = ordered.map((entry) => entry.remote ? `RPC${registered.indexOf(entry)}` : entry.device);
  const args = ordered.length ? [
    ...(endpoints.length ? ["--rpc", endpoints.join(",")] : []),
    "--device", deviceNames.join(","),
    "--split-mode", "layer",
    "--tensor-split", split.join(","),
    "--n-gpu-layers", String(split.reduce((sum, count) => sum + count, 0)),
    "--fit", "off",
  ] : ["--n-gpu-layers", "0", "--fit", "off"];
  const overrides = [];
  if (lazy) {
    args.push("--load-mode", "mmap", "--lazy-mode", "on");
    overrides.push("per_layer_token_embd=CPU");
  }
  if (expertLayers.length) overrides.push(`blk\\.(${expertLayers.join("|")})\\.ffn_(gate|down|up)_exps\\.weight=CPU`);
  if (overrides.length) args.push("--override-tensor", overrides.join(","));
  // Without --no-op-offload, long prompts would copy the host's experts to the GPU for every batch.
  if (expertLayers.length) args.push("--no-op-offload");
  return {
    fits: shortfall === 0,
    ...(input.expertsOnHost ? { expertLayersOnHost: expertLayers.length } : {}),
    shortfallMiB: shortfall,
    placement: [
      { name: input.host.name, layers: left, output: !holder && output > 0, needMiB: Math.ceil(hostNeed), roomMiB: Math.floor(hostRoom) },
      ...devices.map((entry) => ({
        name: entry.name, layers: taken.get(entry)?.layers ?? 0, output: entry === holder,
        needMiB: Math.ceil(taken.get(entry)?.needMiB ?? 0), roomMiB: Math.floor(entry.room),
      })),
    ],
    args,
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const { values } = parseArgs({ options: { plan: { type: "string" }, model: { type: "string" }, json: { type: "boolean" }, "experts-on-host": { type: "boolean" } } });
    if (!values.plan) throw new Error("Usage: node scripts/hive-plan.mjs --plan plan.json [--model model.gguf] [--experts-on-host] [--json]");
    const sizes = values.model ? readGgufSizes(values.model) : {};
    const input = { ...JSON.parse(readFileSync(values.plan, "utf8").replace(/^\uFEFF/, "")), ...sizes };
    if (values["experts-on-host"]) input.expertsOnHost = true;
    const result = planHive(input);
    const diskReadMs = input.host.diskReadMs === undefined ? 0 : amount(input.host.diskReadMs, "host.diskReadMs");
    if (values.json) console.log(JSON.stringify(result, null, 2));
    else {
      for (const row of result.placement) console.log(`${row.name}: ${row.layers} layers${row.output ? " + output" : ""}, ${row.needMiB} of ${row.roomMiB} MiB`);
      if (result.expertLayersOnHost) console.log(`${input.host.name} keeps the experts of ${result.expertLayersOnHost} of the GPU's layers in memory.`);
      if (input.lazyMiB) console.log(`The host reads the ${Math.round(input.lazyMiB)} MiB lookup table from disk as needed.`);
      console.log(result.fits ? (input.lazyMiB ? "Core weights fit in memory." : "Fits in memory.") : `Short by ${result.shortfallMiB} MiB: the host will keep re-reading weights from disk.`);
      if (diskReadMs >= 5 && (input.lazyMiB || !result.fits)) console.log(`Slow model disk: ${diskReadMs} ms for each random read. Everything read from disk while it runs will hold it back; use an SSD.`);
      // The override holds characters a shell would act on.
      console.log(result.args.map((value) => /[|()\\]/.test(value) ? `"${value}"` : value).join(" "));
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
