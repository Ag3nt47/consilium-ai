import { effectiveReserve } from "./model-fit.mjs";

const normalized = (value) => String(value ?? "").trim().toLowerCase();
const finitePositive = (value) => {
  const number = Number(value);
  return Number.isFinite(number) && number > 0 ? number : 0;
};

// Keep the current inventory separate from explicit edits, including a cleared input.
// A name common to two runners or multiple reported sizes cannot identify the weights.
export function placementWeights(models, ollamaModels, edits) {
  const sizes = new Map();
  for (const { name, size } of ollamaModels) {
    const valid = !sizes.has(name) && Number.isSafeInteger(size) && size > 0;
    sizes.set(name, valid ? String(size / 2 ** 30) : "");
  }
  return new Map(models.map(({ id, runner, model }) => {
    const edit = edits.get(id);
    if (edit && edit.model === model && edit.runner === runner) return [id, edit.value];
    return [id, runner === "ollama" ? sizes.get(model) ?? "" : ""];
  }));
}

function normalizedSet(values) {
  return new Set((values ?? []).map(normalized).filter(Boolean));
}

function modelRequirements(model, host) {
  const weightsGiB = finitePositive(model.weightsGiB);
  return {
    weightsGiB,
    memoryGiB: weightsGiB ? weightsGiB + effectiveReserve(host?.runtimeMemoryGiB, model.runtimeMemoryGiB) : 0,
    runners: normalizedSet(model.runners),
    operatingSystems: normalizedSet(model.operatingSystems),
    architectures: normalizedSet(model.architectures),
  };
}

function incompatibility(model, host) {
  if (!host.local && host.connected !== true) return "disconnected";
  if (host.enabled === false) return "disabled";

  const required = modelRequirements(model, host);
  if (!required.weightsGiB) return "invalid model size";
  if (finitePositive(host.availableMemoryGiB) < required.memoryGiB) return "not enough memory";

  const hostRunners = normalizedSet(host.runners);
  if (!hostRunners.size) return "no model runner";
  if (required.runners.size && ![...required.runners].some((runner) => hostRunners.has(runner))) {
    return "no compatible model runner";
  }
  if (required.operatingSystems.size && !required.operatingSystems.has(normalized(host.os))) {
    return "unsupported operating system";
  }
  if (required.architectures.size && !required.architectures.has(normalized(host.architecture))) {
    return "unsupported architecture";
  }
  return null;
}

/** Return compatible hosts in deterministic automatic-placement order. */
export function compatibleModelHosts(model, hosts, options = {}) {
  const currentHostId = String(options.currentHostId ?? "");
  const preferredHostId = String(options.preferredHostId ?? "");
  const preferLocal = options.preferLocal !== false;
  return hosts
    .filter((host) => incompatibility(model, host) === null)
    .map((host, index) => ({ ...host, index }))
    .sort((a, b) => {
      const preferred = Number(b.id === preferredHostId) - Number(a.id === preferredHostId);
      if (preferred) return preferred;
      const current = Number(b.id === currentHostId) - Number(a.id === currentHostId);
      if (current) return current;
      if (preferLocal) {
        const local = Number(Boolean(b.local)) - Number(Boolean(a.local));
        if (local) return local;
      }
      // Tightest fit leaves the roomier host available for a larger model.
      const headroom = (finitePositive(a.availableMemoryGiB) - modelRequirements(model, a).memoryGiB)
        - (finitePositive(b.availableMemoryGiB) - modelRequirements(model, b).memoryGiB);
      if (headroom) return headroom;
      const byId = String(a.id).localeCompare(String(b.id), "en");
      return byId || a.index - b.index;
    })
    .map(({ index: _index, ...host }) => host);
}

/**
 * Place one complete model on one compatible host. The planner never returns a
 * multi-host allocation: routing either uses `hostId`, or fails closed with null.
 */
export function planWholeModelPlacement(model, hosts, options = {}) {
  const requiredMemoryGiB = modelRequirements(model).memoryGiB;
  const candidates = compatibleModelHosts(model, hosts, options);
  const selected = candidates[0];
  const preferredHostId = String(options.preferredHostId ?? "");
  const currentHostId = String(options.currentHostId ?? "");

  if (selected) {
    const source = selected.id === preferredHostId
      ? "preferred"
      : selected.id === currentHostId
        ? "current"
        : "automatic";
    const fallback = preferredHostId && selected.id !== preferredHostId
      ? ` Preferred host ${preferredHostId} is unavailable or incompatible.`
      : "";
    return {
      modelId: String(model.id),
      hostId: String(selected.id),
      hostName: selected.name || String(selected.id),
      requiredMemoryGiB: modelRequirements(model, selected).memoryGiB,
      source,
      candidates: candidates.map((host) => String(host.id)),
      reason: `Placed the whole model on ${selected.name || selected.id}.${fallback}`,
    };
  }

  const reasons = new Map();
  for (const host of hosts) {
    const reason = incompatibility(model, host);
    if (reason) reasons.set(reason, (reasons.get(reason) ?? 0) + 1);
  }
  const detail = [...reasons].map(([reason, count]) => `${count} ${reason}`).join(", ");
  return {
    modelId: String(model.id),
    hostId: null,
    hostName: null,
    requiredMemoryGiB,
    source: "unavailable",
    candidates: [],
    reason: detail ? `No compatible host: ${detail}.` : "No hosts are available.",
  };
}

/** Plan each model independently so a catalog describes where every whole model can run. */
export function planWholeModelPlacements(models, hosts, options = {}) {
  return models.map((model) => planWholeModelPlacement(model, hosts, {
    preferLocal: options.preferLocal,
    preferredHostId: options.preferredHosts?.[model.id],
    currentHostId: options.currentHosts?.[model.id],
  }));
}
