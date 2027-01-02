import { spawnSync } from "node:child_process";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, resolve } from "node:path";
import { isDeepStrictEqual, parseArgs } from "node:util";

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

function writeJson(path, value) {
  writeFileSync(path, JSON.stringify(value, null, 2) + "\n");
}

function readEvidenceFile(path, label, maximum = maxOutputBytes) {
  if (!existsSync(path)) fail(`${label} is missing: ${path}.`);
  const stat = lstatSync(path);
  if (!stat.isFile() || stat.isSymbolicLink() || stat.size > maximum) {
    fail(`${label} must be a regular file no larger than ${maximum} bytes: ${path}.`);
  }
  return readFileSync(path, "utf8");
}

function readJsonEvidence(path, label, maximum = maxConfigBytes) {
  const text = readEvidenceFile(path, label, maximum);
  try {
    return JSON.parse(text.replace(/^\uFEFF/, ""));
  } catch {
    fail(`${label} is not valid JSON: ${path}.`);
  }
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

function selectedCase(config, id) {
  const item = config.cases.find((candidate) => candidate.id === id);
  if (!item) fail(`Unknown benchmark case: ${id}.`);
  return item;
}

function expectedCommand(config, item) {
  const index = config.cases.indexOf(item);
  return commandPlan(config)[index];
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
    const speed = row.avg_ts;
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
    const deviation = row.stddev_ts ?? null;
    if (deviation !== null && (!Number.isFinite(deviation) || deviation < 0)) {
      fail(`${item.id} has an invalid ${target.kind} standard deviation.`);
    }
    measurements[target.kind] = { tokensPerSecond: speed, standardDeviation: deviation };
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
  let expectedLayerCount = 0;
  for (const segment of item.expected.layers) {
    expectedLayerCount += segment.to - segment.from + 1;
    for (let layer = segment.from; layer <= segment.to; layer++) {
      if (assignments.get(layer) !== segment.device) {
        fail(`${item.id} assigned layer ${layer} to ${assignments.get(layer) ?? "no device"}; expected ${segment.device}.`);
      }
    }
  }

  // The plan already requires disjoint segments with no gaps. After checking
  // every planned assignment, any other unique layer is outside the plan.
  if (assignments.size !== expectedLayerCount) fail(`${item.id} reported layers outside the plan.`);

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

function createOutputRoot(config, outputPath, { allowExisting = false, mustExist = false } = {}) {
  const directory = resolve(outputPath);
  const plan = commandPlan(config);
  if (existsSync(directory)) {
    if (!allowExisting) fail(`Choose a new output directory; ${directory} already exists.`);
    const stat = lstatSync(directory);
    if (!stat.isDirectory() || stat.isSymbolicLink()) {
      fail(`The output path must be a regular directory: ${directory}.`);
    }
    const savedPlan = readJsonEvidence(resolve(directory, "plan.json"), "Saved benchmark plan");
    if (!isDeepStrictEqual(savedPlan, plan)) {
      fail(`Saved benchmark plan does not match the current configuration: ${directory}.`);
    }
  } else {
    if (mustExist) fail(`Benchmark evidence directory is missing: ${directory}.`);
    mkdirSync(directory, { recursive: true });
    writeJson(resolve(directory, "plan.json"), plan);
  }
  return { directory, plan };
}

function executeCase(config, item, command, directory) {
  const caseDirectory = resolve(directory, item.id);
  if (existsSync(caseDirectory)) {
    fail(`Evidence already exists for ${item.id}; choose a new output directory or case.`);
  }
  mkdirSync(caseDirectory);
  writeJson(resolve(caseDirectory, "command.json"), command);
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
  writeJson(resolve(caseDirectory, "receipt.json"), receipt);
  if (child.error || child.status !== 0) {
    fail(`${item.id} failed; inspect ${caseDirectory}.`);
  }
  const evidence = parseEvidence(stdout, stderr, item, config);
  const result = { id: item.id, baseline: item.baseline === true, ...evidence };
  writeJson(resolve(caseDirectory, "validated.json"), result);
  return result;
}

function reportFromResults(config, results) {
  const baseline = results.find((item) => item.baseline);
  if (!baseline) fail("Validated results do not contain the configured baseline.");
  for (const item of results) {
    if (!item.baseline) {
      item.changeFromBaselinePercent = {
        prompt: percentChange(item.measurements.prompt.tokensPerSecond, baseline.measurements.prompt.tokensPerSecond),
        generation: percentChange(item.measurements.generation.tokensPerSecond, baseline.measurements.generation.tokensPerSecond),
      };
    }
  }
  return {
    schemaVersion: 1,
    model: config.model,
    executable: config.executable,
    finishedUtc: new Date().toISOString(),
    cases: results,
  };
}

function writeReport(directory, report) {
  const jsonPath = resolve(directory, "report.json");
  const markdownPath = resolve(directory, "report.md");
  if (existsSync(jsonPath) || existsSync(markdownPath)) {
    fail(`Report output already exists in ${directory}; evidence was not replaced.`);
  }
  writeJson(jsonPath, report);
  writeFileSync(markdownPath, markdownReport(report));
}

function run(config, outputPath) {
  const { directory, plan } = createOutputRoot(config, outputPath);
  const results = [];
  for (const [index, item] of config.cases.entries()) {
    results.push(executeCase(config, item, plan[index], directory));
  }
  const report = reportFromResults(config, results);
  writeReport(directory, report);
  return report;
}

function runSelected(config, outputPath, id) {
  const item = selectedCase(config, id);
  const { directory } = createOutputRoot(config, outputPath, { allowExisting: true });
  if (existsSync(resolve(directory, "report.json")) || existsSync(resolve(directory, "report.md"))) {
    fail(`A report already exists in ${directory}; no new case was launched.`);
  }
  return executeCase(config, item, expectedCommand(config, item), directory);
}

function aggregate(config, outputPath) {
  const { directory, plan } = createOutputRoot(config, outputPath, { allowExisting: true, mustExist: true });
  if (existsSync(resolve(directory, "report.json")) || existsSync(resolve(directory, "report.md"))) {
    fail(`Report output already exists in ${directory}; evidence was not re-aggregated.`);
  }
  const results = [];
  for (const [index, item] of config.cases.entries()) {
    const caseDirectory = resolve(directory, item.id);
    if (!existsSync(caseDirectory)) fail(`Evidence directory is missing for ${item.id}: ${caseDirectory}.`);
    const stat = lstatSync(caseDirectory);
    if (!stat.isDirectory() || stat.isSymbolicLink()) {
      fail(`Evidence directory must be a regular directory for ${item.id}: ${caseDirectory}.`);
    }
    const savedCommand = readJsonEvidence(resolve(caseDirectory, "command.json"), `${item.id} command`);
    if (!isDeepStrictEqual(savedCommand, plan[index])) {
      fail(`${item.id} saved command does not match the current configuration.`);
    }
    const receipt = readJsonEvidence(resolve(caseDirectory, "receipt.json"), `${item.id} receipt`);
    if (receipt?.id !== item.id || receipt.exitCode !== 0 || receipt.signal !== null || receipt.error !== null ||
      typeof receipt.startedUtc !== "string" || typeof receipt.finishedUtc !== "string") {
      fail(`${item.id} does not have a successful matching receipt.`);
    }
    const stdout = readEvidenceFile(resolve(caseDirectory, "stdout.json"), `${item.id} stdout`);
    const stderr = readEvidenceFile(resolve(caseDirectory, "stderr.log"), `${item.id} stderr`);
    const result = {
      id: item.id,
      baseline: item.baseline === true,
      ...parseEvidence(stdout, stderr, item, config),
    };
    const savedValidated = readJsonEvidence(resolve(caseDirectory, "validated.json"), `${item.id} validated evidence`);
    if (!isDeepStrictEqual(savedValidated, result)) {
      fail(`${item.id} validated evidence does not match reparsed raw output.`);
    }
    results.push(result);
  }
  const report = reportFromResults(config, results);
  writeReport(directory, report);
  return report;
}

try {
  const { values } = parseArgs({ options: {
    help: { type: "boolean" },
    config: { type: "string" },
    output: { type: "string" },
    run: { type: "boolean" },
    case: { type: "string" },
    aggregate: { type: "boolean" },
  } });
  if (values.help) {
    console.log("Usage: node scripts/llama-split-benchmark.mjs --config PLAN.json [--case ID] [--run --output DIRECTORY]");
    console.log("       node scripts/llama-split-benchmark.mjs --config PLAN.json --aggregate --output DIRECTORY");
    console.log("Without --run or --aggregate, validates the plan and prints exact commands without launching llama.cpp.");
  } else {
    if (!values.config) fail("Pass --config PLAN.json.");
    const config = loadConfig(values.config);
    if (values.aggregate) {
      if (values.run || values.case) fail("--aggregate cannot be combined with --run or --case.");
      if (!values.output) fail("Aggregation requires --output DIRECTORY.");
      const report = aggregate(config, values.output);
      console.log(`Revalidated and aggregated ${report.cases.length} saved cases in ${resolve(values.output)}.`);
    } else if (!values.run) {
      if (values.output) fail("--output requires --run or --aggregate.");
      const plan = commandPlan(config);
      console.log(JSON.stringify(values.case ? [expectedCommand(config, selectedCase(config, values.case))] : plan, null, 2));
    } else {
      if (!values.output) fail("A live run requires --output DIRECTORY.");
      if (values.case) {
        const result = runSelected(config, values.output, values.case);
        console.log(`Validated ${result.id} in ${resolve(values.output)}; aggregate after all cases finish.`);
      } else {
        const report = run(config, values.output);
        console.log(`Validated ${report.cases.length} sequential cases in ${resolve(values.output)}.`);
      }
    }
  }
} catch (error) {
  console.error(`${basename(process.argv[1])}: ${error.message}`);
  process.exitCode = 1;
}
