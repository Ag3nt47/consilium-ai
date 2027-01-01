const MODELS = [
  ["Qwen3 0.6B", 0.6],
  ["Qwen3 1.7B", 1.7],
  ["Qwen3 4B", 4],
  ["Qwen2.5-Coder 7B", 7.61],
  ["Qwen3 8B", 8],
  ["Llama 3.1 8B", 8],
  ["14B class", 14],
  ["32B class", 32],
  ["Llama 3.1 70B", 70],
];

const positive = (value) => Number.isFinite(Number(value)) ? Math.max(0, Number(value)) : 0;
export const gib = (value) => `${value.toFixed(1)} GiB`;

export function equalSplitMemoryGiB(weights, count, overhead) {
  return positive(weights) / count + positive(overhead);
}

export function effectiveReserve(override, fallback) {
  const value = Number(override);
  return override != null && String(override).trim() !== "" && Number.isFinite(value) && value >= 0
    ? value : positive(fallback);
}

export function equalSplitTargets(weights, devices, overhead) {
  return devices.map(({ name, reserve }) => ({
    name, usableGiB: equalSplitMemoryGiB(weights, devices.length, effectiveReserve(reserve, overhead)),
  }));
}

export function weightBudgets(devices, overhead) {
  return devices.map(({ name, memory, reserve }) => ({
    name: name || "Unnamed device",
    capacity: Math.max(0, positive(memory) - effectiveReserve(reserve, overhead)),
  }));
}

// Smallest margin first, so a large host cannot hide a saturated peer.
export function splitHeadroomText(headroom) {
  if (!headroom?.length) return "";
  const tightest = headroom[0].remainingGiB;
  const names = headroom.filter(({ remainingGiB }) => remainingGiB === tightest)
    .map(({ name }) => name).join(", ");
  if (tightest === 0) return `No spare RAM on ${names} after weights and runtime reserve.`;
  const margin = tightest < 0.1 ? "<0.1 GiB" : gib(Math.floor(tightest * 10) / 10);
  return `Smallest margin is ${margin} on ${names} after weights and runtime reserve.`;
}

const weightGiB = (billions, bits) => billions * 1e9 * bits / 8 / 2 ** 30 * (bits < 16 ? 1.15 : 1);

export function modelFit(devices, bits, overhead, customWeights, preferSplit = false, distribution = "balanced") {
  const models = MODELS.map(([name, parameters]) => ({ name, weights: weightGiB(parameters, bits) }));
  if (positive(customWeights) > 0) models.push({ name: "Custom model", weights: positive(customWeights) });
  return fitWeights(models, devices, overhead, preferSplit, distribution);
}

// Only the selected Ollama record supplies the parameter count. Model names and
// file sizes alone do not distinguish quantizations, adapters or mixtures of experts.
export function ollamaPrecisionFit(model, devices, overhead, preferSplit = false, distribution = "balanced") {
  const parameters = model?.details?.parameter_size;
  if (!Number.isSafeInteger(model?.size) || model.size <= 0 || typeof parameters !== "string" || parameters.length > 24) return;
  const match = /^(\d+(?:\.\d+)?)\s*([MB])$/i.exec(parameters.trim());
  if (!match) return;
  const billions = Number(match[1]) * (match[2].toUpperCase() === "M" ? 0.001 : 1);
  if (billions < 1e-9 || !Number.isSafeInteger(Math.round(billions * 1e9))) return;
  const level = model.details.quantization_level;
  const quantization = typeof level === "string" && /^[A-Za-z0-9_.-]{1,32}$/.test(level) ? level : "";
  const variants = [
    { name: quantization ? `Installed (${quantization})` : "Installed", weights: model.size / 2 ** 30 },
    ...[4, 8, 16].map((bits) => ({ name: `${bits}-bit estimate`, weights: weightGiB(billions, bits) })),
  ];
  return {
    parameters: match[1] + match[2].toUpperCase(),
    rows: fitWeights(variants, devices, overhead, preferSplit, distribution),
  };
}

function fitWeights(models, devices, overhead, preferSplit, distribution) {
  const hasMemory = devices.some(({ memory }) => positive(memory) > 0);
  const budgets = weightBudgets(devices, overhead).filter(({ capacity }) => capacity > 0).sort((a, b) => b.capacity - a.capacity);
  const combined = budgets.reduce((sum, { capacity }) => sum + capacity, 0);

  return models.map(({ name, weights }) => {
    const single = budgets.filter(({ capacity }) => capacity >= weights);
    if (single.length && (!preferSplit || budgets.length < 2)) {
      const eligible = single.map((device) => device.name).join(", ");
      const fit = preferSplit
        ? `Split needs two devices with weight capacity. One device: ${eligible}`
        : `One device: ${eligible}`;
      return { name, weights, fit };
    }
    if (combined < weights) {
      const missing = weights - combined;
      const amount = missing < 0.1 ? "<0.1 GiB" : `at least ${gib(missing)}`;
      return { name, weights, fit: hasMemory ? `Needs ${amount} more for weights` : "Enter usable memory" };
    }
    // Balanced splits cap smaller budgets first. Capacity-weighted splits use the
    // same fraction of every device's post-reserve budget.
    const weighted = distribution === "capacity";
    let remaining = weights;
    const selected = [...budgets].reverse().map(({ name, capacity }, index) => {
      const share = weighted ? (capacity / combined) * weights : remaining / (budgets.length - index);
      const allocated = Math.min(capacity, share);
      remaining -= allocated;
      return { name, allocated };
    }).reverse();
    const names = selected.map((device) => device.name).join(" + ");
    const allocation = selected.map(({ name, allocated }) =>
      `${name} ${allocated < 0.05 ? "<0.1 GiB" : gib(allocated)}`
    ).join(", ");
    const label = weighted ? "Capacity-weighted split estimate" : "Split estimate";
    const splitHeadroom = selected.map(({ name, allocated }, i) => {
      const spare = budgets[i].capacity - allocated;
      // Rounding noise below a byte isn't usable memory.
      return { name, remainingGiB: spare < 1 / 2 ** 30 ? 0 : spare };
    }).sort((a, b) => a.remainingGiB - b.remainingGiB);
    return { name, weights, fit: `${label}: ${names} (${allocation})`, allocation: selected, splitHeadroom };
  });
}

export function ggufShardError(names) {
  const shards = names.map((name) => /^(.*)-(\d{5})-of-(\d{5})\.gguf$/i.exec(name));
  const first = shards.find(Boolean);
  if (!first) return names.length > 1 ? "Select one GGUF file or all numbered shards from one model." : undefined;
  const [, model, , countText] = first;
  const count = Number(countText);
  if (shards.some((shard) => !shard || shard[1] !== model || shard[3] !== countText)) {
    return "Select GGUF shards from one model and one shard set.";
  }
  const indices = new Set(shards.map((shard) => Number(shard[2])));
  if (indices.size !== count || shards.length !== count || [...indices].some((index) => index < 1 || index > count)) {
    return `Select all ${count} GGUF shards exactly once.`;
  }
  return undefined;
}
