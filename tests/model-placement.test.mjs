import assert from "node:assert/strict";
import test from "node:test";
import {
  compatibleModelHosts,
  planWholeModelPlacement,
  planWholeModelPlacements,
} from "../src/model-placement.mjs";

const qwen = {
  id: "qwen",
  weightsGiB: 3,
  runtimeMemoryGiB: 1,
  runners: ["ollama", "llama-server"],
};

const hosts = [
  { id: "windows", name: "Windows", availableMemoryGiB: 12, runners: ["ollama"], os: "windows", connected: true },
  { id: "mac", name: "Mac", availableMemoryGiB: 6, runners: ["llama-server"], os: "macos", local: true },
  { id: "linux", name: "Linux", availableMemoryGiB: 5, runners: ["llama-server"], os: "linux", connected: true },
];

test("a model is assigned to exactly one compatible whole-model host", () => {
  const placement = planWholeModelPlacement(qwen, hosts);
  assert.deepEqual(placement, {
    modelId: "qwen",
    hostId: "mac",
    hostName: "Mac",
    requiredMemoryGiB: 4,
    source: "automatic",
    candidates: ["mac", "linux", "windows"],
    reason: "Placed the whole model on Mac.",
  });
  assert.equal("allocation" in placement, false, "whole-model plans never expose split allocations");
});

test("a disconnected peer fails closed and deterministic fallback uses the best fit", () => {
  const unavailableMac = hosts.map((host) => host.id === "mac"
    ? { ...host, local: false, connected: false }
    : host);
  const first = planWholeModelPlacement(qwen, unavailableMac, { preferredHostId: "mac", preferLocal: false });
  const reordered = planWholeModelPlacement(qwen, [...unavailableMac].reverse(), { preferredHostId: "mac", preferLocal: false });
  assert.equal(first.hostId, "linux");
  assert.equal(reordered.hostId, "linux");
  assert.equal(first.source, "automatic");
  assert.match(first.reason, /Preferred host mac is unavailable or incompatible/);
});

test("a compatible current host stays stable before automatic fallback", () => {
  assert.equal(planWholeModelPlacement(qwen, hosts, { currentHostId: "windows" }).hostId, "windows");
  assert.equal(planWholeModelPlacement(qwen, hosts, {
    currentHostId: "windows",
    preferredHostId: "mac",
  }).hostId, "mac", "an explicit compatible preference overrides the saved automatic placement");
  const tooSmall = hosts.map((host) => host.id === "windows" ? { ...host, availableMemoryGiB: 3 } : host);
  assert.equal(planWholeModelPlacement(qwen, tooSmall, { currentHostId: "windows" }).hostId, "mac");
});

test("runner, operating-system, architecture and memory checks reject incompatible hosts", () => {
  const model = {
    id: "metal-only",
    weightsGiB: 5,
    runtimeMemoryGiB: 1,
    runners: ["mlx"],
    operatingSystems: ["macos"],
    architectures: ["arm64"],
  };
  const candidates = [
    { id: "wrong-runner", name: "Wrong runner", availableMemoryGiB: 12, runners: ["ollama"], os: "macos", architecture: "arm64", connected: true },
    { id: "wrong-os", name: "Wrong OS", availableMemoryGiB: 12, runners: ["mlx"], os: "linux", architecture: "arm64", connected: true },
    { id: "wrong-arch", name: "Wrong arch", availableMemoryGiB: 12, runners: ["mlx"], os: "macos", architecture: "x64", connected: true },
    { id: "too-small", name: "Too small", availableMemoryGiB: 5.9, runners: ["mlx"], os: "macos", architecture: "arm64", connected: true },
    { id: "compatible", name: "Compatible", availableMemoryGiB: 8, runners: ["MLX"], os: "macOS", architecture: "ARM64", connected: true },
  ];
  assert.deepEqual(compatibleModelHosts(model, candidates).map(({ id }) => id), ["compatible"]);
});

test("a host without a model runner is rejected even when the model accepts any runner", () => {
  const model = { id: "portable", weightsGiB: 2, runtimeMemoryGiB: 1 };
  const candidates = [
    { id: "runnerless-best-fit", availableMemoryGiB: 3, runners: [], connected: true },
    { id: "runnerless-unknown", availableMemoryGiB: 3.5, connected: true },
    { id: "runnable", availableMemoryGiB: 4, runners: ["llama-server"], connected: true },
  ];

  const placement = planWholeModelPlacement(model, candidates, { preferLocal: false });
  assert.equal(placement.hostId, "runnable");
  assert.deepEqual(placement.candidates, ["runnable"]);
});

test("runtime overhead cannot make invalid model weights placeable", () => {
  for (const weightsGiB of [0, undefined, -1, Number.NaN, Number.POSITIVE_INFINITY]) {
    const placement = planWholeModelPlacement({
      id: `invalid-${String(weightsGiB)}`,
      weightsGiB,
      runtimeMemoryGiB: 1,
      runners: ["llama-server"],
    }, hosts);

    assert.equal(placement.hostId, null, `weights ${String(weightsGiB)} must fail closed`);
    assert.equal(placement.requiredMemoryGiB, 0);
    assert.match(placement.reason, /invalid model size/);
  }
});

test("unplaceable models explain why and catalog planning returns one result per model", () => {
  const placements = planWholeModelPlacements([
    qwen,
    { id: "large", weightsGiB: 30, runners: ["ollama"] },
  ], hosts, { preferredHosts: { qwen: "windows" } });
  assert.equal(placements.length, 2);
  assert.equal(placements[0].hostId, "windows");
  assert.equal(placements[0].source, "preferred");
  assert.equal(placements[1].hostId, null);
  assert.equal(placements[1].source, "unavailable");
  assert.match(placements[1].reason, /No compatible host/);
});

test("per-host estimates affect eligibility and tightest placement without changing default policy", () => {
  const varied = hosts.map((host) => ({
    ...host, runtimeMemoryGiB: host.id === "mac" ? 4 : host.id === "windows" ? 0 : 2,
  }));
  const plan = planWholeModelPlacement(qwen, varied);
  assert.equal(plan.hostId, "linux", "the local host is too small after its own reserve");
  assert.equal(plan.requiredMemoryGiB, 5);
  assert.deepEqual(plan.candidates, ["linux", "windows"]);
  const zero = planWholeModelPlacement(qwen, varied, { preferredHostId: "windows" });
  assert.equal(zero.requiredMemoryGiB, 3, "zero is an explicit override");
  const fallback = planWholeModelPlacement(qwen, varied.map((h) => ({ ...h, runtimeMemoryGiB: NaN })));
  assert.equal(fallback.hostId, "mac");
  assert.equal(fallback.requiredMemoryGiB, 4);
});

test("best-fit compares headroom after each host's individual reserve", () => {
  const candidates = [
    { id: "bigger-raw", availableMemoryGiB: 11, runtimeMemoryGiB: 7, runners: ["ollama"], connected: true },
    { id: "smaller-raw", availableMemoryGiB: 6, runtimeMemoryGiB: 0, runners: ["ollama"], connected: true },
  ];
  const plan = planWholeModelPlacement(qwen, candidates, { preferLocal: false });
  assert.equal(plan.hostId, "bigger-raw");
  assert.equal(plan.requiredMemoryGiB, 10);
});
