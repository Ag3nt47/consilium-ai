#!/usr/bin/env node
// Optional Windows maintenance. No default machine, drive, schedule or write.
// node scripts/archive-oversized-models.mjs --computer COMPUTERNAME --drive X: [--apply]
// The installed Consilium CLI owns the transfer, verification, receipts and rollback path.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, realpathSync } from "node:fs";
import { request } from "node:http";
import { hostname, homedir } from "node:os";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const GiB = 1024 ** 3;
const validSize = n => Number.isSafeInteger(n) && n > 0;
const digest = value => String(value ?? "").replace(/^sha256:/, "");
const tag = name => {
  const model = name.toLowerCase().replace(/^(?:registry\.ollama\.ai\/)?library\//, "");
  return model.includes(":") ? model : model + ":latest";
};
const fresh = (at, now, limit) => validSize(at) && now >= at && now - at <= limit;

export function options(argv, computer = hostname(), os = process.platform) {
  const { values } = parseArgs({ args: argv, options: {
    computer: { type: "string" }, drive: { type: "string" }, apply: { type: "boolean" },
  } });
  if (os !== "win32" || !values.computer || values.computer.toLowerCase() !== computer.toLowerCase()
    || !/^[a-z]:\\?$/i.test(values.drive ?? "")) {
    throw new Error("Specify this Windows computer with --computer NAME and a local --drive X:.");
  }
  return { drive: values.drive[0].toUpperCase() + ":\\", apply: values.apply === true };
}

// Use installed memory. Memory pressure, a context estimate, and the tag's
// total disk space (which can include extra layers) never authorize a move.
export function capacity(hardware) {
  const { ram, adapters, nvidiaMiB } = hardware;
  if (!validSize(ram) || !Array.isArray(adapters) || !adapters.length || !Array.isArray(nvidiaMiB)) return null;
  let cards = 0;
  for (const name of adapters) {
    if (/^NVIDIA /i.test(name)) cards++;
    else if (!/^(?:Intel\(R\) (?:U?HD Graphics|Iris)|Virtual Display Driver$)/i.test(name)) return null;
  }
  if (cards !== nvidiaMiB.length || !nvidiaMiB.every(validSize)) return null;
  const bytes = ram + nvidiaMiB.reduce((sum, mib) => sum + Math.ceil(mib / 1024) * GiB, 0);
  return validSize(bytes) ? bytes : null;
}

export function idle(hive, power, now) {
  const local = hive?.local;
  return hive?.version === 1 && hive.state === "idle" && fresh(hive.at_ms, now, 45_000)
    && validSize(hive.writer_pid) && validSize(hive.writer_started_ms)
    && local?.state === "idle" && local.turns === 0 && local.commands === 0 && local.doing_tasks === 0
    && local.board_unreadable === false && local.turn_probe_failed === false
    && Array.isArray(hive.peers) && hive.peers.every(p => p.state === "idle" && fresh(p.at_ms, now, 45_000))
    && power?.writer_pid === hive.writer_pid && fresh(power.at_ms, now, 30_000)
    && Array.isArray(power.cards) && power.cards.every(card => card.state === "off");
}

function reserved(state) {
  const { council, custom, models } = state;
  if (!Array.isArray(council?.members) || !Array.isArray(custom) || !models || typeof models !== "object" || Array.isArray(models)) return null;
  const active = new Set([...council.members, ...(council.local_joined ?? []), council.local_ai_favorite].filter(Boolean));
  const protectedTags = new Set();
  for (const id of active) {
    protectedTags.add(tag(id));
    if (models[id]) protectedTags.add(tag(models[id]));
  }
  for (const card of custom) {
    if (!card?.id || typeof card.model !== "string") return null;
    if (!active.has(card.id)) continue;
    if (!card.model.trim()) return null; // An automatic first-model choice could use any tag.
    protectedTags.add(tag(card.model));
  }
  return protectedTags;
}

export function candidates(state) {
  if (!state || !idle(state.hive, state.power, state.now) || !state.healthy || !state.writerMatches
    || !Array.isArray(state.loaded) || state.loaded.length || !Array.isArray(state.tags)) return [];
  const bytes = capacity(state.hardware);
  const protect = reserved(state);
  if (!bytes || !protect) return [];
  return state.tags.filter(model => {
    const { name, details } = model;
    return typeof name === "string" && /^[a-z0-9][a-z0-9._-]*:[a-z0-9][a-z0-9._-]*$/i.test(name)
      && !/embed|rerank|cloud|bge-|minilm|bert|(?:^|-)e5-/i.test(name)
      && !model.remote_host && !model.remote_model && !protect.has(tag(name))
      && details?.format === "gguf" && /^(?:llama|qwen[23]|gemma[23]?|phi[34]|mistral|granite|starcoder2)$/i.test(details.family)
      && validSize(model.size) && model.size > bytes && /^[a-f0-9]{64}$/.test(digest(model.digest))
      && state.tags.filter(m => digest(m.digest) === digest(model.digest) || tag(m.name) === tag(name)).length === 1;
  });
}

export function oversized(model, manifestBytes, show, limit) {
  if (!validSize(limit) || createHash("sha256").update(manifestBytes).digest("hex") !== digest(model.digest)) return false;
  const manifest = JSON.parse(manifestBytes);
  const weights = manifest.layers?.filter(layer => layer.mediaType === "application/vnd.ollama.image.model");
  return manifest.schemaVersion === 2 && weights?.length === 1 && validSize(weights[0].size)
    && weights[0].size > limit && weights[0].size <= model.size && /^sha256:[a-f0-9]{64}$/.test(weights[0].digest)
    && !show.remote_host && !show.remote_model && Array.isArray(show.capabilities)
    && show.capabilities.includes("completion") && !show.capabilities.includes("embedding")
    && show.model_info?.["general.architecture"] === model.details.family
    && !Object.keys(show.model_info).some(k => k.endsWith(".expert_count"));
}

// Review one transfer at a time. An idle snapshot from before a long copy is
// never used to authorize a second tag. No command is evaluated by a shell.
export async function archivePass({ drive, apply }, { scan, proof, cli }) {
  const before = await scan();
  const reports = [];
  for (const model of candidates(before)) {
    if (!await proof(model, capacity(before.hardware))) continue;
    const args = ["model-archive", "move", model.name, drive];
    cli(args);
    if (apply) {
      const latest = await scan();
      const current = candidates(latest).find(m => m.name === model.name && m.digest === model.digest);
      if (!current || capacity(latest.hardware) !== capacity(before.hardware)) continue;
      cli([...args, "--apply"]);
    }
    reports.push({ model: model.name, action: apply ? "archived" : "preview" });
  }
  return reports;
}

function ollama(route, model) {
  return new Promise((resolve, reject) => {
    const req = request({ hostname: "127.0.0.1", port: 11434, path: "/api/" + route,
      method: model ? "POST" : "GET", headers: { "Content-Type": "application/json" }, signal: AbortSignal.timeout(20_000) }, res => {
      let data = "";
      res.setEncoding("utf8");
      res.on("error", reject);
      res.on("data", chunk => {
        data += chunk;
        if (data.length > 8 * 1024 * 1024) res.destroy(new Error("Oversized Ollama response"));
      });
      res.on("end", () => {
        try {
          if (res.statusCode !== 200) throw new Error("Local Ollama inventory unavailable");
          resolve(JSON.parse(data));
        } catch (error) { reject(error); }
      });
    });
    req.on("error", reject);
    req.end(model ? JSON.stringify({ model }) : undefined);
  });
}

function read(path) {
  const file = lstatSync(path);
  if (!file.isFile() || file.size > 4 * 1024 * 1024 || relative(path, realpathSync.native(path)) !== "") {
    throw new Error("Expected an ordinary local model or profile file.");
  }
  return readFileSync(path);
}

function windows({ drive }) {
  const exe = join(process.env.LOCALAPPDATA, "Consilium", "consilium.exe");
  const base = process.env.CONSILIUM_DATA || join(process.env.APPDATA, "io.github.ag3nt47.consilium");
  const store = process.env.OLLAMA_MODELS || join(homedir(), ".ollama", "models");
  const profile = file => JSON.parse(read(join(base, file)));
  const system = join(process.env.SystemRoot, "System32");
  const run = (cmd, args, timeout = 30_000) => execFileSync(cmd, args, { encoding: "utf8", windowsHide: true, timeout, stdio: ["ignore", "pipe", "pipe"] }).trim();
  async function scan() {
    const hive = profile("hivemind-status.json");
    if (!idle(hive, profile("local-power-status.json"), Date.now())) return null;
    const script = `
      $ErrorActionPreference = 'Stop'
      $v = Get-Volume -DriveLetter ${drive[0]}
      $p = Get-Process -Id ${hive.writer_pid}
      [PSCustomObject]@{
        healthy = ($v.HealthStatus -eq 'Healthy' -and ($v.OperationalStatus -join ',') -eq 'OK' -and $v.DriveType -in 'Fixed','Removable')
        writer = $p.Path
        started = ([DateTimeOffset]$p.StartTime).ToUnixTimeMilliseconds()
        ram = (Get-CimInstance Win32_PhysicalMemory | Measure-Object -Property Capacity -Sum).Sum
        adapters = @(Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name })
      } | ConvertTo-Json -Compress`;
    const info = JSON.parse(run(join(system, "WindowsPowerShell", "v1.0", "powershell.exe"), ["-NoProfile", "-NonInteractive", "-Command", script]));
    if (!info.healthy || info.started !== hive.writer_started_ms || relative(exe, info.writer) !== "") return null;
    const nvidiaMiB = info.adapters.some(name => /^NVIDIA /i.test(name))
      ? run(join(system, "nvidia-smi.exe"), ["--query-gpu=memory.total", "--format=csv,noheader,nounits"]).split(/\r?\n/).map(Number) : [];
    const tags = (await ollama("tags")).models;
    const loaded = (await ollama("ps")).models;
    const latest = profile("hivemind-status.json");
    return { hive: latest, power: profile("local-power-status.json"), healthy: info.healthy,
      writerMatches: latest.writer_pid === hive.writer_pid && latest.writer_started_ms === info.started,
      hardware: { ram: info.ram, adapters: info.adapters, nvidiaMiB }, tags, loaded, council: profile("council.json"),
      custom: profile("custom-ais.json"), models: profile("models.json"), now: Date.now() };
  }
  async function proof(model, limit) {
    const [name, version] = model.name.split(":");
    const manifest = read(join(store, "manifests", "registry.ollama.ai", "library", name, version));
    return oversized(model, manifest, await ollama("show", model.name), limit);
  }
  return { scan, proof, cli: args => run(exe, args, 6 * 60 * 60 * 1000) };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const settings = options(process.argv.slice(2));
    const reports = await archivePass(settings, windows(settings));
    console.log(JSON.stringify({ mode: settings.apply ? "apply" : "preview", reports }));
  } catch (error) {
    console.error("Model archive deferred:", error.message.split("\n")[0]);
    process.exitCode = 1;
  }
}
