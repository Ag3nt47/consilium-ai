#!/usr/bin/env node
// Compensating memory & feature-reclaim helper for running local offline AI models.
//
// Safely frees reclaimable local-AI memory before starting a local model (such as Qwen2.5-Coder-3B
// or DeepSeek-R1-8B) without requiring administrator rights and without closing user applications:
//   1. Unloads idle models held in Ollama via `keep_alive: 0` (leaves the Ollama service running).
//   2. Stops only Consilium-owned local inference workers (`--owned-pid` or `--state-file`)
//      outside `--keep-port` / `--keep-pid` when memory is needed or `--stop-idle-servers` is
//      requested. Unknown matching processes are reported only and never stopped.
//   3. Measures available RAM before/after across macOS, Windows, and Linux and reports top RAM
//      consumers and optional Consilium features to pause when memory remains short.
//
// Usage:
//   node scripts/local-ai-compensate.mjs --need-mb 3072 --keep-port 8080 --dry-run --json

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { freemem, platform, totalmem } from "node:os";
import { basename, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export const DEFAULT_OLLAMA_URL = "http://127.0.0.1:11434";
export const LOCAL_SERVER_BASENAMES = new Set([
  "llama-server",
  "ggml-rpc-server",
  "ollama-runner",
]);

function fail(message) {
  throw new Error(message);
}

export function isLoopbackUrl(raw) {
  try {
    const parsed = new URL(raw);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
    const host = parsed.hostname.toLowerCase();
    return host === "127.0.0.1" || host === "localhost" || host === "::1" || host === "[::1]";
  } catch {
    return false;
  }
}

export function parseArgs(argv) {
  const options = {
    needMb: 0,
    keepPorts: new Set(),
    keepPids: new Set(),
    ownedPids: new Set(),
    stateFile: null,
    ollamaUrl: DEFAULT_OLLAMA_URL,
    useOllama: true,
    stopIdleServers: false,
    dryRun: false,
    json: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--dry-run") {
      options.dryRun = true;
    } else if (arg === "--json") {
      options.json = true;
    } else if (arg === "--no-ollama") {
      options.useOllama = false;
    } else if (arg === "--stop-idle-servers") {
      options.stopIdleServers = true;
    } else if (arg === "--need-mb") {
      const value = Number(argv[i + 1]);
      if (!Number.isFinite(value) || value < 0 || value > 1024 * 1024) {
        fail(`Invalid --need-mb value: ${argv[i + 1] ?? ""}`);
      }
      options.needMb = Math.round(value);
      i += 1;
    } else if (arg === "--keep-port") {
      const port = Number(argv[i + 1]);
      if (!Number.isInteger(port) || port < 1 || port > 65535) {
        fail(`Invalid --keep-port value: ${argv[i + 1] ?? ""}`);
      }
      options.keepPorts.add(port);
      i += 1;
    } else if (arg === "--keep-pid") {
      const pid = Number(argv[i + 1]);
      if (!Number.isInteger(pid) || pid < 1) {
        fail(`Invalid --keep-pid value: ${argv[i + 1] ?? ""}`);
      }
      options.keepPids.add(pid);
      i += 1;
    } else if (arg === "--owned-pid") {
      const pid = Number(argv[i + 1]);
      if (!Number.isInteger(pid) || pid < 1) {
        fail(`Invalid --owned-pid value: ${argv[i + 1] ?? ""}`);
      }
      options.ownedPids.add(pid);
      i += 1;
    } else if (arg === "--state-file") {
      const filePath = (argv[i + 1] ?? "").trim();
      if (!filePath) {
        fail("Invalid --state-file value: path must not be empty");
      }
      options.stateFile = filePath;
      i += 1;
    } else if (arg === "--ollama-url") {
      const url = argv[i + 1] ?? "";
      if (!isLoopbackUrl(url)) {
        fail(`--ollama-url must be a loopback http(s) URL, got ${JSON.stringify(url)}`);
      }
      options.ollamaUrl = url.replace(/\/+$/, "");
      i += 1;
    } else {
      fail(
        `Unknown option ${arg}. Usage: local-ai-compensate.mjs [--need-mb N] [--keep-port PORT] [--keep-pid PID] [--owned-pid PID] [--state-file PATH] [--ollama-url URL] [--no-ollama] [--stop-idle-servers] [--dry-run] [--json]`,
      );
    }
  }
  return options;
}

export function parseDarwinVmStat(text, totalBytes = totalmem(), freeBytes = freemem()) {
  const pageMatch = text.match(/page size of (\d+) bytes/i);
  const pageSize = pageMatch ? Number(pageMatch[1]) : 4096;
  const readPages = (label) => {
    const escaped = label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const match = text.match(new RegExp(`^${escaped}:\\s+(\\d+)\\.`, "m"));
    return match ? Number(match[1]) : 0;
  };
  const freePages = readPages("Pages free");
  const inactivePages = readPages("Pages inactive");
  const speculativePages = readPages("Pages speculative");
  const purgeablePages = readPages("Pages purgeable");
  const reclaimableBytes =
    (freePages + inactivePages + speculativePages + purgeablePages) * pageSize;
  const availableBytes = Math.min(totalBytes, Math.max(freeBytes, reclaimableBytes));
  return {
    totalMb: Math.round(totalBytes / (1024 * 1024)),
    availableMb: Math.round(availableBytes / (1024 * 1024)),
    source: "vm_stat",
  };
}

export function parseLinuxMeminfo(text, totalBytes = totalmem(), freeBytes = freemem()) {
  const totalMatch = text.match(/^MemTotal:\s+(\d+)\s+kB/m);
  const availMatch = text.match(/^MemAvailable:\s+(\d+)\s+kB/m);
  const totalMb = totalMatch ? Math.round(Number(totalMatch[1]) / 1024) : Math.round(totalBytes / (1024 * 1024));
  const availableMb = availMatch ? Math.round(Number(availMatch[1]) / 1024) : Math.round(freeBytes / (1024 * 1024));
  return { totalMb, availableMb, source: availMatch ? "/proc/meminfo" : "os.freemem" };
}

export function measureMemory(osPlatform = platform()) {
  const totalBytes = totalmem();
  const freeBytes = freemem();
  try {
    if (osPlatform === "darwin") {
      const out = execFileSync("vm_stat", [], { encoding: "utf8", timeout: 4000 });
      return parseDarwinVmStat(out, totalBytes, freeBytes);
    }
    if (osPlatform === "linux") {
      const text = readFileSync("/proc/meminfo", "utf8");
      return parseLinuxMeminfo(text, totalBytes, freeBytes);
    }
    if (osPlatform === "win32") {
      const out = execFileSync(
        "powershell.exe",
        [
          "-NoProfile",
          "-Command",
          "Get-CimInstance Win32_OperatingSystem | Select-Object FreePhysicalMemory,TotalVisibleMemorySize | ConvertTo-Json -Compress",
        ],
        { encoding: "utf8", timeout: 5000 },
      );
      const parsed = JSON.parse(out.trim());
      if (parsed && Number.isFinite(parsed.FreePhysicalMemory) && Number.isFinite(parsed.TotalVisibleMemorySize)) {
        return {
          totalMb: Math.round(Number(parsed.TotalVisibleMemorySize) / 1024),
          availableMb: Math.round(Number(parsed.FreePhysicalMemory) / 1024),
          source: "Win32_OperatingSystem",
        };
      }
    }
  } catch {
    // Fall back to Node's portable os.freemem/os.totalmem below.
  }
  return {
    totalMb: Math.round(totalBytes / (1024 * 1024)),
    availableMb: Math.round(freeBytes / (1024 * 1024)),
    source: "os.freemem",
  };
}

export function extractPortFromArgs(cmdLine) {
  const tokens = String(cmdLine || "").trim().split(/\s+/);
  for (let i = 0; i < tokens.length; i += 1) {
    const token = tokens[i];
    if (token.startsWith("--port=")) {
      const p = Number(token.slice("--port=".length).replace(/^["']|["']$/g, ""));
      if (Number.isInteger(p) && p >= 1 && p <= 65535) return p;
    }
    if ((token === "--port" || token === "-p") && i + 1 < tokens.length) {
      const p = Number(tokens[i + 1].replace(/^["']|["']$/g, ""));
      if (Number.isInteger(p) && p >= 1 && p <= 65535) return p;
    }
  }
  return null;
}

export function normalizeCommandBasename(rawName) {
  const base = basename(String(rawName || "").trim()).toLowerCase();
  return base.endsWith(".exe") ? base.slice(0, -4) : base;
}

export function extractExecutable(args) {
  const trimmed = String(args || "").trim();
  if (!trimmed) return "";
  const macAppMatch = trimmed.match(/^(.+?\.app\/Contents\/MacOS\/[^\s]+(?:\s+[^\s-]+)*)/i);
  if (macAppMatch) return macAppMatch[1];
  return trimmed.split(/\s+/)[0] || "";
}

export function parseUnixPs(text) {
  const processes = [];
  for (const line of String(text || "").split(/\r?\n/)) {
    const match = line.match(/^\s*(\d+)\s+(\d+)\s+(.*)$/);
    if (!match) continue;
    const pid = Number(match[1]);
    const rssKb = Number(match[2]);
    const args = match[3].trim();
    if (!Number.isInteger(pid) || pid <= 0 || !args) continue;
    const executable = extractExecutable(args);
    processes.push({
      pid,
      rssMb: Math.round((Number.isFinite(rssKb) ? rssKb : 0) / 1024),
      name: normalizeCommandBasename(executable),
      rawName: executable,
      args,
      port: extractPortFromArgs(args),
    });
  }
  return processes;
}

export function listProcesses(osPlatform = platform()) {
  try {
    if (osPlatform === "win32") {
      const out = execFileSync(
        "powershell.exe",
        [
          "-NoProfile",
          "-Command",
          "Get-CimInstance Win32_Process | Select-Object ProcessId,WorkingSetSize,Name,CommandLine | ConvertTo-Json -Compress",
        ],
        { encoding: "utf8", timeout: 6000 },
      );
      const raw = JSON.parse(out.trim() || "[]");
      const list = Array.isArray(raw) ? raw : [raw];
      return list
        .filter((item) => item && Number.isInteger(item.ProcessId) && item.ProcessId > 0)
        .map((item) => ({
          pid: item.ProcessId,
          rssMb: Math.round(Number(item.WorkingSetSize || 0) / (1024 * 1024)),
          name: normalizeCommandBasename(item.Name),
          rawName: String(item.Name || ""),
          args: String(item.CommandLine || item.Name || ""),
          port: extractPortFromArgs(item.CommandLine || ""),
        }));
    }
    const out = execFileSync("ps", ["-ax", "-o", "pid=,rss=,args="], {
      encoding: "utf8",
      timeout: 5000,
    });
    return parseUnixPs(out);
  } catch {
    return [];
  }
}

export function loadOwnedState(stateFile, readFile = readFileSync) {
  const ownedPids = new Set();
  const pidPorts = new Map();
  if (!stateFile) return { ownedPids, pidPorts };

  let raw;
  try {
    raw = readFile(stateFile, "utf8");
  } catch (err) {
    if (err && err.code === "ENOENT") return { ownedPids, pidPorts };
    throw err;
  }

  const parsed = JSON.parse(raw);
  const recordEntry = (entry) => {
    if (Number.isInteger(entry) && entry > 0) {
      ownedPids.add(entry);
      return;
    }
    if (!entry || typeof entry !== "object") return;
    const pid = Number(entry.pid);
    if (!Number.isInteger(pid) || pid <= 0) return;
    ownedPids.add(pid);
    const port = Number(entry.port);
    if (Number.isInteger(port) && port >= 1 && port <= 65535) {
      pidPorts.set(pid, port);
    }
  };

  if (Array.isArray(parsed)) {
    for (const item of parsed) recordEntry(item);
  } else if (parsed && typeof parsed === "object") {
    for (const key of ["ownedPids", "pids", "servers"]) {
      if (Array.isArray(parsed[key])) {
        for (const item of parsed[key]) recordEntry(item);
      }
    }
    if (parsed.running && typeof parsed.running === "object" && !Array.isArray(parsed.running)) {
      for (const item of Object.values(parsed.running)) recordEntry(item);
    }
  }

  return { ownedPids, pidPorts };
}

export function findIdleLocalServers(
  processes,
  keepPorts = new Set(),
  selfPid = process.pid,
  ownedPids = new Set(),
  keepPids = new Set(),
  pidPorts = new Map(),
) {
  if (!ownedPids || ownedPids.size === 0) return [];
  return processes.filter((proc) => {
    if (proc.pid === selfPid) return false;
    if (!LOCAL_SERVER_BASENAMES.has(proc.name)) return false;
    if (!ownedPids.has(proc.pid)) return false;
    if (keepPids && keepPids.has(proc.pid)) return false;
    const effectivePort = proc.port ?? pidPorts.get(proc.pid) ?? null;
    if (effectivePort !== null && keepPorts.has(effectivePort)) return false;
    return true;
  });
}

export function findUnownedLocalServers(
  processes,
  selfPid = process.pid,
  ownedPids = new Set(),
) {
  return processes.filter((proc) => {
    if (proc.pid === selfPid) return false;
    if (!LOCAL_SERVER_BASENAMES.has(proc.name)) return false;
    return !ownedPids || !ownedPids.has(proc.pid);
  });
}

function stopProcess(pid, osPlatform = platform()) {
  if (osPlatform === "win32") {
    execFileSync("taskkill", ["/PID", String(pid), "/T", "/F"], {
      stdio: "ignore",
      timeout: 5000,
    });
    return;
  }
  process.kill(pid, "SIGTERM");
}

async function fetchJson(url, options = {}) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), options.timeoutMs || 2500);
  try {
    const response = await fetch(url, { ...options, signal: controller.signal });
    if (!response.ok) return null;
    return await response.json();
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

export async function unloadOllamaModels(ollamaUrl, { dryRun = false, fetchImpl = fetchJson } = {}) {
  if (!isLoopbackUrl(ollamaUrl)) return [];
  const ps = await fetchImpl(`${ollamaUrl}/api/ps`, { method: "GET", timeoutMs: 2000 });
  const models = Array.isArray(ps?.models) ? ps.models : [];
  const actions = [];
  for (const entry of models) {
    const modelName = typeof entry?.name === "string" ? entry.name : entry?.model;
    if (!modelName) continue;
    const sizeMb = Math.round(Number(entry?.size || 0) / (1024 * 1024));
    if (dryRun) {
      actions.push({
        kind: "ollama-unload",
        target: modelName,
        status: "would-unload",
        estimatedMb: sizeMb,
      });
      continue;
    }
    const res = await fetchImpl(`${ollamaUrl}/api/generate`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ model: modelName, keep_alive: 0 }),
      timeoutMs: 5000,
    });
    actions.push({
      kind: "ollama-unload",
      target: modelName,
      status: res ? "unloaded" : "unload-failed",
      estimatedMb: sizeMb,
    });
  }
  return actions;
}

export function buildFeatureHints(shortByMb, totalMb) {
  const hints = [];
  if (shortByMb > 0 || totalMb <= 8 * 1024) {
    hints.push("Keep other local AI models powered off while this model runs.");
    hints.push("Unload local Whisper speech transcription when voice input is idle.");
    hints.push("Pause animated Telemetry Backdrop / wallpaper preloads and keep parallel cloud agents at 1.");
  }
  return hints;
}

export function summarizeTopProcesses(processes, limit = 5) {
  const grouped = new Map();
  for (const proc of processes) {
    const key = proc.rawName ? basename(proc.rawName) : proc.name;
    if (!key) continue;
    grouped.set(key, (grouped.get(key) || 0) + proc.rssMb);
  }
  return [...grouped.entries()]
    .filter(([, mb]) => mb > 0)
    .sort((a, b) => b[1] - a[1])
    .slice(0, limit)
    .map(([name, mb]) => ({ name, rssMb: mb }));
}

export async function runCompensate(options, deps = {}) {
  const osPlatform = deps.platform || platform();
  const measure = deps.measureMemory || (() => measureMemory(osPlatform));
  const listProcs = deps.listProcesses || (() => listProcesses(osPlatform));
  const killProc = deps.stopProcess || ((pid) => stopProcess(pid, osPlatform));
  const sleep = deps.sleep || ((ms) => new Promise((r) => setTimeout(r, ms)));
  const unloadOllama =
    deps.unloadOllamaModels || ((url, opts) => unloadOllamaModels(url, opts));

  const before = measure();
  const actions = [];

  if (options.useOllama) {
    const ollamaActions = await unloadOllama(options.ollamaUrl, { dryRun: options.dryRun });
    actions.push(...ollamaActions);
  }

  let current = before;
  if (!options.dryRun && actions.some((a) => a.status === "unloaded")) {
    await sleep(400);
    current = measure();
  }

  const state = loadOwnedState(options.stateFile, deps.readFileSync || readFileSync);
  const ownedPids = new Set([...(options.ownedPids || []), ...state.ownedPids]);
  const keepPids = options.keepPids || new Set();
  const keepPorts = options.keepPorts || new Set();

  const processes = listProcs();
  const unownedServers = findUnownedLocalServers(processes, deps.selfPid, ownedPids);
  const shouldStopServers =
    options.stopIdleServers || (options.needMb > 0 && current.availableMb < options.needMb);
  if (shouldStopServers) {
    const idleServers = findIdleLocalServers(
      processes,
      keepPorts,
      deps.selfPid,
      ownedPids,
      keepPids,
      state.pidPorts,
    );
    for (const srv of idleServers) {
      if (options.dryRun) {
        actions.push({
          kind: "stop-idle-server",
          target: `${srv.name} (pid ${srv.pid}${srv.port ? `, port ${srv.port}` : ""})`,
          status: "would-stop",
          estimatedMb: srv.rssMb,
        });
        continue;
      }
      try {
        killProc(srv.pid);
        actions.push({
          kind: "stop-idle-server",
          target: `${srv.name} (pid ${srv.pid}${srv.port ? `, port ${srv.port}` : ""})`,
          status: "stopped",
          estimatedMb: srv.rssMb,
        });
      } catch (err) {
        actions.push({
          kind: "stop-idle-server",
          target: `${srv.name} (pid ${srv.pid})`,
          status: `failed: ${err.message || err}`,
          estimatedMb: srv.rssMb,
        });
      }
    }
    for (const srv of unownedServers) {
      actions.push({
        kind: "observe-unowned-server",
        target: `${srv.name} (pid ${srv.pid}${srv.port ? `, port ${srv.port}` : ""})`,
        status: "reported-only",
        estimatedMb: srv.rssMb,
      });
    }
    if (!options.dryRun && actions.some((a) => a.status === "stopped")) {
      await sleep(500);
    }
  }

  const after = options.dryRun ? before : measure();
  const freedMb = Math.max(0, after.availableMb - before.availableMb);
  const shortByMb =
    options.needMb > after.availableMb ? options.needMb - after.availableMb : 0;
  const topProcesses = shortByMb > 0 ? summarizeTopProcesses(listProcs(), 5) : [];
  const featureHints = buildFeatureHints(shortByMb, after.totalMb);

  return {
    ok: shortByMb === 0,
    dryRun: options.dryRun,
    platform: osPlatform,
    needMb: options.needMb,
    before,
    after,
    freedMb,
    shortByMb,
    actions,
    observedLocalServers: unownedServers.map((srv) => ({
      pid: srv.pid,
      name: srv.name,
      port: srv.port,
      rssMb: srv.rssMb,
    })),
    topProcesses,
    featureHints,
  };
}

function formatReport(report) {
  const lines = [
    `Local AI memory check (${report.platform}, ${report.after.source}): ${report.after.availableMb} MiB available of ${report.after.totalMb} MiB total`,
  ];
  if (report.freedMb > 0) {
    lines.push(`Freed ~${report.freedMb} MiB (was ${report.before.availableMb} MiB).`);
  }
  if (report.actions.length > 0) {
    lines.push("Actions:");
    for (const a of report.actions) {
      lines.push(`  - [${a.status}] ${a.kind}: ${a.target} (~${a.estimatedMb} MiB)`);
    }
  } else {
    lines.push("Actions: none needed.");
  }
  if (report.shortByMb > 0) {
    lines.push(`Still short by ${report.shortByMb} MiB for ${report.needMb} MiB target.`);
    if (report.topProcesses.length > 0) {
      lines.push("Largest processes:");
      for (const p of report.topProcesses) {
        lines.push(`  - ${p.name}: ${p.rssMb} MiB`);
      }
    }
  }
  if (report.featureHints.length > 0) {
    lines.push("Feature compensations:");
    for (const h of report.featureHints) lines.push(`  - ${h}`);
  }
  return lines.join("\n");
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  const report = await runCompensate(options);
  if (options.json) {
    console.log(JSON.stringify(report, null, 2));
  } else {
    console.log(formatReport(report));
  }
}

const invoked = process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url;
if (invoked) {
  main().catch((err) => {
    console.error(`local-ai-compensate failed: ${err.message || err}`);
    process.exitCode = 1;
  });
}
