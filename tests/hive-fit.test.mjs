import assert from "node:assert/strict";
import test from "node:test";
import { hiveCapacity } from "../src/hive-fit.mjs";

const local = { total_memory_mb: 16384, available_memory_mb: 8192, gpu_shared: true, gpu_memory_mb: 8192 };
const peer = { node_id: "p", name: "Desk", connected: true };
const report = {
  computer: "Desk", total_memory_mb: 8192, available_memory_mb: 8192, tools: ["rpc-server"],
  supports_request_id: true, request_id: "now",
};
const status = (...peers) => ({ enabled: true, node_id: "me", name: "Home", peers });
const client = (overrides = {}) => ({
  localToolInventory: async () => ["llama-server"],
  linkStatus: async () => status(peer),
  requestPeerResources: async () => "now",
  peerResources: async () => ({ p: report }),
  ...overrides,
});

test("a split reserves headroom on each host, counts free RAM once and ignores duplicate aliases", async () => {
  const api = client({
    localToolInventory: async () => ["llama-cli"],
    linkStatus: async () => status(peer, peer, { ...peer, node_id: "alias" }, { ...peer, node_id: "other" }),
    peerResources: async () => ({
      p: report, alias: { ...report, computer: " DESK " },
      other: { ...report, computer: "Studio", tools: ["ggml-rpc-server"], available_memory_mb: 4096 },
      unpaired: { ...report, computer: "Unknown" },
    }),
  });
  assert.equal(await hiveCapacity(api, local), (8192 - 2048) + (8192 - 3072 - 2048) + (4096 - 2048));
});

test("no resource request without local capacity, a compatible client and a connected peer", async () => {
  let requests = 0;
  const requestPeerResources = async () => { requests++; return "now"; };
  for (const override of [{ localToolInventory: async () => ["ollama"] },
    { linkStatus: async () => status({ ...peer, connected: false }) },
    { linkStatus: async () => status({ ...peer, node_id: "me" }) }]) {
    assert.equal(await hiveCapacity(client({ ...override, requestPeerResources }), local), 0);
  }
  assert.equal(await hiveCapacity(client({ requestPeerResources }), { ...local, available_memory_mb: 1024 }), 0);
  assert.equal(requests, 0);
});

test("a stale resource report cannot supply capacity before a fresh reply", async () => {
  let scans = 0;
  const api = client({ peerResources: async () => ({ p: ++scans === 1
    ? { ...report, request_id: "old" } : { ...report, tools: ["ollama"] } }) });
  assert.equal(await hiveCapacity(api, local), 0);
  assert.equal(scans, 2);
});

test("unknown, impossible and disconnected peer capacities do not count", async () => {
  for (const change of [{ tools: ["ollama"] }, { computer: "HOME" }, { total_memory_mb: 0 },
    { available_memory_mb: 9000 }, { available_memory_mb: 2048 }, { available_memory_mb: undefined }]) {
    const api = client({ peerResources: async () => ({ p: { ...report, ...change } }) });
    assert.equal(await hiveCapacity(api, local), 0);
  }
  let checks = 0;
  assert.equal(await hiveCapacity(client({ linkStatus: async () => ++checks === 1 ? status(peer) : status() }), local), 0);
  assert.equal(await hiveCapacity(client({ peerResources: async () => { throw new Error("offline"); } }), local), 0);
});
