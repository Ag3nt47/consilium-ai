import test from "node:test";
import assert from "node:assert/strict";
import {
  buildFeatureHints,
  extractPortFromArgs,
  findIdleLocalServers,
  findUnownedLocalServers,
  isLoopbackUrl,
  loadOwnedState,
  parseArgs,
  parseDarwinVmStat,
  parseLinuxMeminfo,
  parseUnixPs,
  runCompensate,
  summarizeTopProcesses,
  unloadOllamaModels,
} from "../scripts/local-ai-compensate.mjs";

test("parseArgs validates ports, owned/keep pids, state-file, memory target, and loopback Ollama URLs", () => {
  const parsed = parseArgs([
    "--need-mb",
    "3072",
    "--keep-port",
    "8080",
    "--keep-port",
    "8081",
    "--keep-pid",
    "111",
    "--owned-pid",
    "222",
    "--state-file",
    "/tmp/localpower.json",
    "--dry-run",
    "--json",
  ]);
  assert.equal(parsed.needMb, 3072);
  assert.deepEqual([...parsed.keepPorts], [8080, 8081]);
  assert.deepEqual([...parsed.keepPids], [111]);
  assert.deepEqual([...parsed.ownedPids], [222]);
  assert.equal(parsed.stateFile, "/tmp/localpower.json");
  assert.equal(parsed.dryRun, true);
  assert.equal(parsed.json, true);

  assert.equal(isLoopbackUrl("http://127.0.0.1:11434"), true);
  assert.equal(isLoopbackUrl("http://localhost:11434"), true);
  assert.equal(isLoopbackUrl("https://evil.example.com"), false);
  assert.throws(() => parseArgs(["--ollama-url", "https://evil.example.com"]), /loopback/);
  assert.throws(() => parseArgs(["--keep-port", "99999"]), /Invalid --keep-port/);
  assert.throws(() => parseArgs(["--owned-pid", "0"]), /Invalid --owned-pid/);
  assert.throws(() => parseArgs(["--keep-pid", "-5"]), /Invalid --keep-pid/);
  assert.throws(() => parseArgs(["--state-file", "   "]), /Invalid --state-file/);
});

test("memory parsers compute available RAM on macOS vm_stat and Linux /proc/meminfo", () => {
  const vmStat = [
    "Mach Virtual Memory Statistics: (page size of 4096 bytes)",
    "Pages free:                               102400.",
    "Pages active:                             500000.",
    "Pages inactive:                           256000.",
    "Pages speculative:                         25600.",
    "Pages purgeable:                          128000.",
  ].join("\n");
  const macMem = parseDarwinVmStat(vmStat, 8 * 1024 * 1024 * 1024, 200 * 1024 * 1024);
  assert.equal(macMem.totalMb, 8192);
  assert.equal(macMem.availableMb, 2000);
  assert.equal(macMem.source, "vm_stat");

  const meminfo = "MemTotal:       16384000 kB\nMemAvailable:    6144000 kB\n";
  const linuxMem = parseLinuxMeminfo(meminfo);
  assert.equal(linuxMem.totalMb, 16000);
  assert.equal(linuxMem.availableMb, 6000);
  assert.equal(linuxMem.source, "/proc/meminfo");
});

test("process inspection targets only Consilium-owned local servers and reports unknown servers without stopping them", () => {
  const psOutput = [
    "  101 2097152 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome --type=renderer",
    "  202 2200000 /opt/local/llama-server -m qwen.gguf --port 8080",
    "  303 4800000 /opt/local/llama-server -m deepseek.gguf --port=8081",
    "  404  512000 /opt/local/ggml-rpc-server --port 50052",
    "  505 1500000 /opt/local/llama-server -m custom.gguf -c 4096",
  ].join("\n");
  const procs = parseUnixPs(psOutput);
  assert.equal(procs.length, 5);
  assert.equal(procs[0].name, "google chrome");
  assert.equal(extractPortFromArgs("llama-server --port=8081"), 8081);
  assert.equal(extractPortFromArgs("llama-server --port 8080"), 8080);
  assert.equal(extractPortFromArgs("llama-server -m custom.gguf -c 4096"), null);

  // Without explicit owned PIDs, nothing is eligible for stopping.
  assert.deepEqual(findIdleLocalServers(procs, new Set([8080]), 999), []);

  // Only PID 303 (owned, not on keepPort 8080) is eligible; 404 (split-model ggml-rpc-server)
  // and 505 (portless llama-server) remain unowned and are reported only.
  const owned = new Set([202, 303]);
  const idle = findIdleLocalServers(procs, new Set([8080]), 999, owned);
  assert.deepEqual(
    idle.map((p) => p.pid),
    [303],
  );
  const unowned = findUnownedLocalServers(procs, 999, owned);
  assert.deepEqual(
    unowned.map((p) => p.pid),
    [404, 505],
  );
  const top = summarizeTopProcesses(procs, 2);
  assert.equal(top[0].name, "llama-server");
});

test("loadOwnedState reads Consilium local-power state records and missing files safely", () => {
  const missing = loadOwnedState("/nonexistent/state.json", () => {
    const err = new Error("ENOENT");
    err.code = "ENOENT";
    throw err;
  });
  assert.equal(missing.ownedPids.size, 0);

  const loaded = loadOwnedState("/tmp/localpower.json", () =>
    JSON.stringify({
      running: {
        deepseek: { pid: 303, port: 8081 },
        qwen: { pid: 202, port: 8080 },
      },
    }),
  );
  assert.deepEqual([...loaded.ownedPids].sort((a, b) => a - b), [202, 303]);
  assert.equal(loaded.pidPorts.get(303), 8081);
});

test("unloadOllamaModels uses keep_alive 0 without killing the daemon", async () => {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    if (url.endsWith("/api/ps")) {
      return { models: [{ name: "qwen2.5-coder:3b", size: 2 * 1024 * 1024 * 1024 }] };
    }
    return { done: true };
  };
  const dry = await unloadOllamaModels("http://127.0.0.1:11434", { dryRun: true, fetchImpl });
  assert.equal(dry.length, 1);
  assert.equal(dry[0].status, "would-unload");
  assert.equal(calls.length, 1);

  const live = await unloadOllamaModels("http://127.0.0.1:11434", { dryRun: false, fetchImpl });
  assert.equal(live[0].status, "unloaded");
  assert.equal(calls[2].url, "http://127.0.0.1:11434/api/generate");
  assert.equal(JSON.parse(calls[2].init.body).keep_alive, 0);
});

test("runCompensate frees Ollama weights and Consilium-owned servers while only reporting unrelated servers", async () => {
  let step = 0;
  const killed = [];
  const options = parseArgs(["--need-mb", "3072", "--keep-port", "8080", "--owned-pid", "55", "--owned-pid", "56"]);
  const report = await runCompensate(options, {
    platform: "darwin",
    selfPid: 1,
    sleep: async () => {},
    measureMemory: () => {
      step += 1;
      if (step === 1) return { totalMb: 8192, availableMb: 1200, source: "vm_stat" };
      if (step === 2) return { totalMb: 8192, availableMb: 2000, source: "vm_stat" };
      return { totalMb: 8192, availableMb: 3500, source: "vm_stat" };
    },
    unloadOllamaModels: async () => [
      { kind: "ollama-unload", target: "llama3:8b", status: "unloaded", estimatedMb: 800 },
    ],
    listProcesses: () => [
      { pid: 55, rssMb: 1800, name: "llama-server", rawName: "llama-server", args: "--port 8081", port: 8081 },
      { pid: 56, rssMb: 1900, name: "llama-server", rawName: "llama-server", args: "--port 8080", port: 8080 },
      { pid: 66, rssMb: 1200, name: "llama-server", rawName: "llama-server", args: "--port 9090", port: 9090 },
      { pid: 67, rssMb: 512, name: "ggml-rpc-server", rawName: "ggml-rpc-server", args: "--host 0.0.0.0", port: null },
      { pid: 68, rssMb: 900, name: "llama-server", rawName: "llama-server", args: "-m custom.gguf", port: null },
      { pid: 77, rssMb: 900, name: "firefox", rawName: "firefox", args: "firefox", port: null },
    ],
    stopProcess: (pid) => killed.push(pid),
  });

  assert.deepEqual(killed, [55]);
  assert.equal(report.ok, true);
  assert.equal(report.freedMb, 2300);
  assert.equal(report.shortByMb, 0);
  assert.deepEqual(
    report.observedLocalServers.map((s) => s.pid),
    [66, 67, 68],
  );
  assert.equal(report.actions.filter((a) => a.status === "stopped").length, 1);
  assert.equal(report.actions.filter((a) => a.status === "reported-only").length, 3);
  assert.ok(buildFeatureHints(0, 8192).length >= 2);
});
