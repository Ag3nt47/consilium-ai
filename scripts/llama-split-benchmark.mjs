import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, resolve } from "node:path";
import { parseArgs } from "node:util";

const maxConfigBytes = 1024 * 1024;
const maxOutputBytes = 32 * 1024 * 1024;
const idPattern = /^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/;
const controlledArguments = new Set([
  "-m", "--model", "-p", "--n-prompt", "-n", "--n-gen", "-r", "--repetitions",
  "-t", "--threads", "--flash-attn", "--load-mode", "--repack", "--output", "--verbose",
]);

function fail(message) {
  throw new Error(message);
}

function finiteInteger(value, label, { minimum = 0, maximum = 1_000_000 } = {}) {
  if (!Number.isInteger(value) || value < minimum || value > maximum) {
    fail(`${label} must be an integer from ${minimum} through ${maximum}.`);
  }
  return value;
}

function stringArray(value, label) {
  if (!Array.isArray(value) || value.some((item) => typeof item !== "string" || !item || /[\x00-\x1f\x7f]/.test(item))) {
    fail(`${label} must contain nonempty command arguments without control characters.`);
  }
  return value;
}

function argumentValue(args, names, label, { required = true } = {}) {
  const matches = [];
  for (let index = 0; index < args.length; index++) {
    if (names.includes(args[index])) {
      if (index + 1 >= args.length || names.includes(args[index + 1])) {
        fail(`${label} needs one value.`);
      }
      matches.push(args[index + 1]);
    }
  }
  if (matches.length > 1 || (required && matches.length !== 1)) {
    fail(`${label} must be specified exactly once.`);
  }
  return matches[0];
}

function normalizedTensorSplit(value, label) {
  if (value === undefined) return "0.00";
  const parts = value.split(/[;/]/);
  if (!parts.length || parts.some((part) => !part || !Number.isFinite(Number(part)) || Number(part) < 0)) {
    fail(`${label} must contain nonnegative numeric device weights.`);
  }
  let last = parts.length - 1;
  while (last > 0 && Number(parts[last]) === 0) last--;
  return parts.slice(0, last + 1).map((part) => Number(part).toFixed(2)).join("/");
}

function expectedReportedSettings(item, config) {
  return {
    devices: argumentValue(item.args, ["-dev", "--device"], `cases.${item.id}.device`),
    split_mode: argumentValue(item.args, ["-sm", "--split-mode"], `cases.${item.id}.splitMode`),
    tensor_split: normalizedTensorSplit(
      argumentValue(item.args, ["-ts", "--tensor-split"], `cases.${item.id}.tensorSplit`),
      `cases.${item.id}.tensorSplit`,
    ),
    load_mode: config.settings.loadMode,
    flash_attn: config.settings.flashAttention ? 1 : 0,
    repack: config.settings.repack,
  };
}

function isOmittedDefault(field, expected) {
  return (field === "split_mode" && expected === "layer") ||
    (field === "tensor_split" && expected === "0.00") ||
    (field === "load_mode" && expected === "auto") ||
    (field === "repack" && expected === true);
}

function loadConfig(path) {
  const stat = statSync(path);
  if (!stat.isFile() || stat.size > maxConfigBytes) fail("Choose a benchmark configuration up to 1 MiB.");
  const config = JSON.parse(readFileSync(path, "utf8").replace(/^\uFEFF/, ""));
  if (config.schemaVersion !== 1 || typeof config.executable !== "string" || !config.executable ||
    typeof config.model !== "string" || !config.model || !config.settings || !Array.isArray(config.cases)) {
    fail("The benchmark configuration is missing required schema 1 fields.");
  }
  stringArray(config.executableArgs ?? [], "executableArgs");
  const settings = config.settings;
  finiteInteger(settings.promptTokens, "settings.promptTokens", { minimum: 1 });
  finiteInteger(settings.generationTokens, "settings.generationTokens", { minimum: 1 });
  finiteInteger(settings.repetitions, "settings.repetitions", { minimum: 1, maximum: 100 });
  finiteInteger(settings.threads, "settings.threads", { minimum: 1, maximum: 1024 });
  finiteInteger(settings.timeoutMs, "settings.timeoutMs", { minimum: 1000, maximum: 3_600_000 });
  if (typeof settings.flashAttention !== "boolean" || typeof settings.repack !== "boolean" ||
    !["auto", "none", "mmap", "mlock", "mmap+mlock", "dio"].includes(settings.loadMode)) {
    fail("settings must select boolean flashAttention/repack values and a supported loadMode.");
  }
  if (config.cases.length < 2 || config.cases.length > 16) fail("Configure between two and sixteen benchmark cases.");
  const ids = new Set();
  let baselines = 0;
  for (const item of config.cases) {
    if (!item || typeof item.id !== "string" || !idPattern.test(item.id) || ids.has(item.id)) {
      fail("Every benchmark case needs a unique lowercase id of at most 64 characters.");
    }
    ids.add(item.id);
    stringArray(item.args, `cases.${item.id}.args`);
    if (item.args.some((argument) => controlledArguments.has(argument) ||
      [...controlledArguments].some((name) => argument.startsWith(`${name}=`)))) {
      fail(`cases.${item.id}.args cannot override controlled benchmark settings.`);
    }
    if (item.baseline === true) baselines++;
    const expected = item.expected;
    if (!expected || !Array.isArray(expected.layers) || !expected.layers.length) {
      fail(`cases.${item.id}.expected.layers is required.`);
    }
    finiteInteger(expected.nGpuLayers, `cases.${item.id}.expected.nGpuLayers`);
    const seenLayers = new Set();
    for (const segment of expected.layers) {
      finiteInteger(segment.from, `cases.${item.id}.layers.from`);
      finiteInteger(segment.to, `cases.${item.id}.layers.to`);
      if (segment.to < segment.from || typeof segment.device !== "string" || !segment.device.trim()) {
        fail(`cases.${item.id} has an invalid layer segment.`);
      }
      for (let layer = segment.from; layer <= segment.to; layer++) {
        if (seenLayers.has(layer)) fail(`cases.${item.id} assigns layer ${layer} more than once.`);
        seenLayers.add(layer);
      }
    }
    const highestLayer = Math.max(...seenLayers);
    for (let layer = 0; layer <= highestLayer; layer++) {
      if (!seenLayers.has(layer)) fail(`cases.${item.id} does not assign layer ${layer}.`);
    }
    const required = expected.requiredModelBuffers ?? [];
    const forbidden = expected.forbiddenModelBuffers ?? [];
    if (![required, forbidden].every((values) => Array.isArray(values) &&
      values.every((name) => typeof name === "string" && name.trim() === name && name))) {
      fail(`cases.${item.id} buffer names must be nonempty exact strings.`);
    }
    if (new Set(required).size !== required.length || new Set(forbidden).size !== forbidden.length ||
      required.some((name) => forbidden.includes(name))) {
      fail(`cases.${item.id} has duplicate or contradictory buffer requirements.`);
    }
    const reported = expectedReportedSettings(item, config);
    if (!["none", "layer", "row", "tensor"].includes(reported.split_mode)) {
      fail(`cases.${item.id}.splitMode is unsupported.`);
    }
  }
  if (baselines !== 1) fail("Exactly one benchmark case must set baseline to true.");
  return config;
}

function commonArguments(config) {
  const settings = config.settings;
  return [
    ...(config.executableArgs ?? []),
    "-m", config.model,
    "-p", String(settings.promptTokens),
    "-n", String(settings.generationTokens),
    "-r", String(settings.repetitions),
    "-t", String(settings.threads),
    "--flash-attn", settings.flashAttention ? "on" : "off",
    "--load-mode", settings.loadMode,
    "--repack", settings.repack ? "1" : "0",
    "--output", "json",
    "--verbose",
  ];
}

function commandPlan(config) {
  const common = commonArguments(config);
  return config.cases.map((item) => ({
    id: item.id,
    baseline: item.baseline === true,
    executable: config.executable,
    workingDirectory: dirname(config.executable),
    arguments: [...common, ...item.args],
  }));
}

function parseEvidence(stdout, stderr, item, config) {
  const evidenceLog = stderr.replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "");
  let rows;
  try {
    const parsed = JSON.parse(stdout);
    rows = Array.isArray(parsed) ? parsed : [parsed];
  } catch {
    fail(`${item.id} did not produce valid llama-bench JSON on stdout.`);
  }
  if (rows.length !== 2) fail(`${item.id} must report exactly two measurement rows.`);
  const wanted = [
    { nPrompt: config.settings.promptTokens, nGen: 0, kind: "prompt" },
    { nPrompt: 0, nGen: config.settings.generationTokens, kind: "generation" },
  ];
  const expectedSettings = expectedReportedSettings(item, config);
  const measurements = {};
  for (const target of wanted) {
    const matching = rows.filter((row) => row?.n_prompt === target.nPrompt && row?.n_gen === target.nGen);
    if (matching.length !== 1) fail(`${item.id} is missing one exact ${target.kind} measurement.`);
    const row = matching[0];
    const speed = Number(row.avg_ts);
    if (!Number.isFinite(speed) || speed <= 0 || row.n_gpu_layers !== item.expected.nGpuLayers ||
      row.n_threads !== config.settings.threads || row.model_filename !== config.model) {
      fail(`${item.id} has an invalid ${target.kind} measurement or configuration.`);
    }
    if (Object.hasOwn(row, "repack") && typeof row.repack !== "boolean") {
      fail(`${item.id} reported a non-boolean repack setting.`);
    }
    for (const [field, expected] of Object.entries(expectedSettings)) {
      if (!Object.hasOwn(row, field)) {
        if (isOmittedDefault(field, expected)) continue;
        fail(`${item.id} reported an unexpected or missing ${field} setting.`);
      }
      if (row[field] !== expected) {
        fail(`${item.id} reported an unexpected or missing ${field} setting.`);
      }
    }
    measurements[target.kind] = {
      tokensPerSecond: speed,
      standardDeviation: Number.isFinite(Number(row.stddev_ts)) ? Number(row.stddev_ts) : null,
    };
  }

  const assignments = new Map();
  const assignmentPattern = /^load_tensors:\s+layer\s+(\d+)\s+assigned to device\s+([^,\r\n]+)/gm;
  for (const match of evidenceLog.matchAll(assignmentPattern)) {
    const layer = Number(match[1]);
    const device = match[2].trim();
    const previous = assignments.get(layer);
    if (previous && previous !== device) fail(`${item.id} reported conflicting assignments for layer ${layer}.`);
    assignments.set(layer, device);
  }
  for (const segment of item.expected.layers) {
    for (let layer = segment.from; layer <= segment.to; layer++) {
      if (assignments.get(layer) !== segment.device) {
        fail(`${item.id} assigned layer ${layer} to ${assignments.get(layer) ?? "no device"}; expected ${segment.device}.`);
      }
    }
  }

  const buffers = new Map();
  const bufferPattern = /^load_tensors:\s+(.+?)\s+model buffer size =\s*([\d.]+) MiB$/gm;
  for (const match of evidenceLog.matchAll(bufferPattern)) {
    const value = Number(match[2]);
    if (Number.isFinite(value)) buffers.set(match[1].trim(), (buffers.get(match[1].trim()) ?? 0) + value);
  }
  for (const name of item.expected.requiredModelBuffers ?? []) {
    if (!(buffers.get(name) > 0)) fail(`${item.id} did not load a nonzero ${name} model buffer.`);
  }
  for (const name of item.expected.forbiddenModelBuffers ?? []) {
    if (buffers.has(name)) fail(`${item.id} unexpectedly used the forbidden ${name} model buffer.`);
  }
  return {
    measurements,
    layers: [...assignments].sort(([left], [right]) => left - right).map(([layer, device]) => ({ layer, device })),
    modelBuffersMiB: Object.fromEntries(buffers),
  };
}

function percentChange(value, baseline) {
  return Math.round(((value / baseline) - 1) * 1000) / 10;
}

function markdownReport(report) {
  const lines = [
    "# llama.cpp split benchmark report",
    "",
    `Generated: ${report.finishedUtc}`,
    "",
    "| Case | Prompt tok/s | Change | Generation tok/s | Change |",
    "| --- | ---: | ---: | ---: | ---: |",
  ];
  for (const item of report.cases) {
    const prompt = item.measurements.prompt.tokensPerSecond;
    const generation = item.measurements.generation.tokensPerSecond;
    const promptChange = item.baseline ? "baseline" : `${item.changeFromBaselinePercent.prompt.toFixed(1)}%`;
    const generationChange = item.baseline ? "baseline" : `${item.changeFromBaselinePercent.generation.toFixed(1)}%`;
    lines.push(`| ${item.id} | ${prompt.toFixed(6)} | ${promptChange} | ${generation.toFixed(6)} | ${generationChange} |`);
  }
  lines.push("", "The table reports measured throughput only. It does not infer why a case was faster or slower.", "");
  return lines.join("\n");
}

function run(config, outputPath) {
  const directory = resolve(outputPath);
  if (existsSync(directory)) fail(`Choose a new output directory; ${directory} already exists.`);
  mkdirSync(directory, { recursive: true });
  const plan = commandPlan(config);
  writeFileSync(resolve(directory, "plan.json"), JSON.stringify(plan, null, 2) + "\n");
  const results = [];
  for (const [index, item] of config.cases.entries()) {
    const command = plan[index];
    const caseDirectory = resolve(directory, item.id);
    mkdirSync(caseDirectory);
    writeFileSync(resolve(caseDirectory, "command.json"), JSON.stringify(command, null, 2) + "\n");
    const startedUtc = new Date().toISOString();
    const child = spawnSync(config.executable, command.arguments, {
      cwd: command.workingDirectory,
      encoding: "utf8",
      maxBuffer: maxOutputBytes,
      timeout: config.settings.timeoutMs,
      windowsHide: true,
    });
    const stdout = child.stdout ?? "";
    const stderr = child.stderr ?? "";
    writeFileSync(resolve(caseDirectory, "stdout.json"), stdout);
    writeFileSync(resolve(caseDirectory, "stderr.log"), stderr);
    const receipt = {
      id: item.id,
      startedUtc,
      finishedUtc: new Date().toISOString(),
      exitCode: child.status,
      signal: child.signal,
      error: child.error?.message ?? null,
    };
    writeFileSync(resolve(caseDirectory, "receipt.json"), JSON.stringify(receipt, null, 2) + "\n");
    if (child.error || child.status !== 0) {
      fail(`${item.id} failed; inspect ${caseDirectory}.`);
    }
    const evidence = parseEvidence(stdout, stderr, item, config);
    const result = { id: item.id, baseline: item.baseline === true, ...evidence };
    results.push(result);
    writeFileSync(resolve(caseDirectory, "validated.json"), JSON.stringify(result, null, 2) + "\n");
  }
  const baseline = results.find((item) => item.baseline);
  for (const item of results) {
    if (!item.baseline) {
      item.changeFromBaselinePercent = {
        prompt: percentChange(item.measurements.prompt.tokensPerSecond, baseline.measurements.prompt.tokensPerSecond),
        generation: percentChange(item.measurements.generation.tokensPerSecond, baseline.measurements.generation.tokensPerSecond),
      };
    }
  }
  const report = {
    schemaVersion: 1,
    model: config.model,
    executable: config.executable,
    finishedUtc: new Date().toISOString(),
    cases: results,
  };
  writeFileSync(resolve(directory, "report.json"), JSON.stringify(report, null, 2) + "\n");
  writeFileSync(resolve(directory, "report.md"), markdownReport(report));
  return report;
}

try {
  const { values } = parseArgs({ options: {
    help: { type: "boolean" },
    config: { type: "string" },
    output: { type: "string" },
    run: { type: "boolean" },
  } });
  if (values.help) {
    console.log("Usage: node scripts/llama-split-benchmark.mjs --config PLAN.json [--run --output DIRECTORY]");
    console.log("Without --run, validates the plan and prints the exact sequential commands without launching llama.cpp.");
  } else {
    if (!values.config) fail("Pass --config PLAN.json.");
    const config = loadConfig(values.config);
    if (!values.run) {
      console.log(JSON.stringify(commandPlan(config), null, 2));
    } else {
      if (!values.output) fail("A live run requires --output DIRECTORY.");
      const report = run(config, values.output);
      console.log(`Validated ${report.cases.length} sequential cases in ${resolve(values.output)}.`);
    }
  }
} catch (error) {
  console.error(`${basename(process.argv[1])}: ${error.message}`);
  process.exitCode = 1;
}
