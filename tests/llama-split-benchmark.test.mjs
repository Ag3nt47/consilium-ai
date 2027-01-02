import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

function workspace(t, { mismatch = false, resultFault = null } = {}) {
  const directory = mkdtempSync(join(tmpdir(), "consilium-split-benchmark-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const fixture = join(directory, "fixture.mjs");
  writeFileSync(fixture, `
const args = process.argv.slice(2);
const value = (name) => args[args.indexOf(name) + 1];
const model = value("-m");
const id = value("--fixture-case");
const split = id === "split";
const wrong = ${JSON.stringify(mismatch)} && split;
const tensorSplit = value("--tensor-split").split(/[;/]/).map(Number)
  .map((part) => part.toFixed(2)).join("/");
const rows = [
  { n_prompt: Number(value("-p")), n_gen: 0, n_gpu_layers: split ? 13 : 12,
    n_threads: Number(value("-t")), model_filename: model, avg_ts: split ? 50 : 100,
    stddev_ts: 1, devices: value("--device"), tensor_split: tensorSplit,
    load_mode: value("--load-mode"),
    flash_attn: value("--flash-attn") === "on" ? 1 : 0, repack: false },
  { n_prompt: 0, n_gen: Number(value("-n")), n_gpu_layers: split ? 13 : 12,
    n_threads: Number(value("-t")), model_filename: model, avg_ts: split ? 5 : 6,
    stddev_ts: 0.2, devices: value("--device"), tensor_split: tensorSplit,
    load_mode: value("--load-mode"),
    flash_attn: value("--flash-attn") === "on" ? 1 : 0, repack: false },
];
if (!split) {
  for (const row of rows) row.split_mode = value("--split-mode");
}
const fault = ${JSON.stringify(resultFault)};
if (split && fault?.startsWith("missing:")) {
  delete rows[0][fault.slice("missing:".length)];
} else if (split && fault?.startsWith("mismatch:")) {
  const field = fault.slice("mismatch:".length);
  const mismatches = {
    devices: "Vulkan0",
    split_mode: "none",
    tensor_split: "3.00/12.00",
    load_mode: "mlock",
    flash_attn: 1,
    repack: true,
  };
  rows[0][field] = mismatches[field];
} else if (split && fault === "extra-row") {
  rows.push({ ...rows[0], n_prompt: 1 });
} else if (split && fault === "non-boolean-repack") {
  rows[0].repack = 0;
} else if (split && fault === "boolean-speed") {
  rows[0].avg_ts = true;
} else if (split && fault === "array-speed") {
  rows[1].avg_ts = [5];
} else if (split && fault === "negative-deviation") {
  rows[1].stddev_ts = -1;
} else if (split && fault === "extra-layer") {
  console.error("load_tensors: layer 033 assigned to device RPC1, is_swa = 0");
}
for (let layer = 0; layer <= 32; layer++) {
  const device = split
    ? (layer < 20 ? "CPU" : layer === 20 ? (wrong ? "CPU" : "RPC0") : "Vulkan0")
    : (layer <= 20 ? "CPU" : "Vulkan0");
  console.error(\`load_tensors: layer \${String(layer).padStart(3)} assigned to device \${device}, is_swa = 0\`);
}
console.error("load_tensors: CPU_Mapped model buffer size = 2500.00 MiB");
if (split) console.error("load_tensors: RPC0 model buffer size = 117.03 MiB");
console.error("load_tensors: Vulkan0 model buffer size = 1698.34 MiB");
console.log(JSON.stringify(rows));
`);
  const config = join(directory, "plan.json");
  writeFileSync(config, JSON.stringify({
    schemaVersion: 1,
    executable: process.execPath,
    executableArgs: [fixture],
    model: join(directory, "model.gguf"),
    settings: {
      promptTokens: 128,
      generationTokens: 32,
      repetitions: 3,
      threads: 4,
      timeoutMs: 10_000,
      flashAttention: false,
      loadMode: "mmap",
      repack: false,
    },
    cases: [
      {
        id: "direct",
        baseline: true,
        args: ["-ngl", "12", "--device", "Vulkan0", "--split-mode", "none",
          "--tensor-split", "1", "--fixture-case", "direct"],
        expected: {
          nGpuLayers: 12,
          layers: [
            { from: 0, to: 20, device: "CPU" },
            { from: 21, to: 32, device: "Vulkan0" },
          ],
          requiredModelBuffers: ["CPU_Mapped", "Vulkan0"],
          forbiddenModelBuffers: ["CPU_REPACK"],
        },
      },
      {
        id: "split",
        args: ["-ngl", "13", "--device", "RPC0/Vulkan0", "--split-mode", "layer",
          "--tensor-split", "1/12", "--fixture-case", "split"],
        expected: {
          nGpuLayers: 13,
          layers: [
            { from: 0, to: 19, device: "CPU" },
            { from: 20, to: 20, device: "RPC0" },
            { from: 21, to: 32, device: "Vulkan0" },
          ],
          requiredModelBuffers: ["CPU_Mapped", "RPC0", "Vulkan0"],
          forbiddenModelBuffers: ["CPU_REPACK"],
        },
      },
    ],
  }, null, 2));
  return { directory, config };
}

function invoke(...args) {
  return spawnSync(process.execPath, ["scripts/llama-split-benchmark.mjs", ...args], {
    cwd: process.cwd(),
    encoding: "utf8",
  });
}

test("plan mode prints exact commands without launching the executable", (t) => {
  const { config } = workspace(t);
  const result = invoke("--config", config);
  assert.equal(result.status, 0, result.stderr);
  const plan = JSON.parse(result.stdout);
  assert.equal(plan.length, 2);
  assert.deepEqual(plan.map((item) => item.id), ["direct", "split"]);
  assert.deepEqual(plan[0].arguments.slice(-2), ["--fixture-case", "direct"]);
  assert.ok(plan[0].arguments.includes("--repack"));
  assert.equal(plan[0].arguments[plan[0].arguments.indexOf("--repack") + 1], "0");
  assert.equal(plan[0].arguments[plan[0].arguments.indexOf("--load-mode") + 1], "mmap");
});

test("live mode records validated evidence and baseline deltas", (t) => {
  const { directory, config } = workspace(t);
  const output = join(directory, "output");
  const result = invoke("--config", config, "--run", "--output", output);
  assert.equal(result.status, 0, result.stderr);
  const report = JSON.parse(readFileSync(join(output, "report.json"), "utf8"));
  assert.equal(report.cases.length, 2);
  assert.deepEqual(report.cases[1].changeFromBaselinePercent, { prompt: -50, generation: -16.7 });
  assert.equal(report.cases[1].layers.find((row) => row.layer === 20).device, "RPC0");
  assert.equal(report.cases[1].modelBuffersMiB.RPC0, 117.03);
  assert.match(readFileSync(join(output, "report.md"), "utf8"), /measured throughput only/i);
  for (const name of ["command.json", "stdout.json", "stderr.log", "receipt.json", "validated.json"]) {
    assert.equal(existsSync(join(output, "split", name)), true, name);
  }
});

test("case mode runs one selected case at a time and aggregation reparses both", (t) => {
  const { directory, config } = workspace(t);
  const output = join(directory, "output");
  const direct = invoke("--config", config, "--run", "--case", "direct", "--output", output);
  assert.equal(direct.status, 0, direct.stderr);
  assert.equal(existsSync(join(output, "direct", "validated.json")), true);
  assert.equal(existsSync(join(output, "split")), false);
  assert.equal(existsSync(join(output, "report.json")), false);

  const split = invoke("--config", config, "--run", "--case", "split", "--output", output);
  assert.equal(split.status, 0, split.stderr);
  assert.equal(existsSync(join(output, "split", "validated.json")), true);
  assert.equal(existsSync(join(output, "report.json")), false);

  const aggregated = invoke("--config", config, "--aggregate", "--output", output);
  assert.equal(aggregated.status, 0, aggregated.stderr);
  const report = JSON.parse(readFileSync(join(output, "report.json"), "utf8"));
  assert.deepEqual(report.cases.map((item) => item.id), ["direct", "split"]);
  assert.deepEqual(report.cases[1].changeFromBaselinePercent, { prompt: -50, generation: -16.7 });
});

test("case mode rejects unknown cases and never replaces existing evidence", (t) => {
  const { directory, config } = workspace(t);
  const output = join(directory, "output");
  const unknown = invoke("--config", config, "--run", "--case", "missing", "--output", output);
  assert.equal(unknown.status, 1);
  assert.match(unknown.stderr, /Unknown benchmark case: missing/);
  assert.equal(existsSync(output), false);

  const first = invoke("--config", config, "--run", "--case", "direct", "--output", output);
  assert.equal(first.status, 0, first.stderr);
  const command = readFileSync(join(output, "direct", "command.json"), "utf8");
  const repeated = invoke("--config", config, "--run", "--case", "direct", "--output", output);
  assert.equal(repeated.status, 1);
  assert.match(repeated.stderr, /Evidence already exists for direct/);
  assert.equal(readFileSync(join(output, "direct", "command.json"), "utf8"), command);
});

test("aggregation rejects missing and unsuccessful evidence before writing a report", (t) => {
  const { directory, config } = workspace(t);
  const output = join(directory, "output");
  const absent = invoke("--config", config, "--aggregate", "--output", output);
  assert.equal(absent.status, 1);
  assert.match(absent.stderr, /Benchmark evidence directory is missing/);
  assert.equal(existsSync(output), false);

  const direct = invoke("--config", config, "--run", "--case", "direct", "--output", output);
  assert.equal(direct.status, 0, direct.stderr);
  const missing = invoke("--config", config, "--aggregate", "--output", output);
  assert.equal(missing.status, 1);
  assert.match(missing.stderr, /Evidence directory is missing for split/);
  assert.equal(existsSync(join(output, "report.json")), false);

  const split = invoke("--config", config, "--run", "--case", "split", "--output", output);
  assert.equal(split.status, 0, split.stderr);
  const receiptPath = join(output, "split", "receipt.json");
  const receipt = JSON.parse(readFileSync(receiptPath, "utf8"));
  receipt.exitCode = 1;
  writeFileSync(receiptPath, JSON.stringify(receipt));
  const unsuccessful = invoke("--config", config, "--aggregate", "--output", output);
  assert.equal(unsuccessful.status, 1);
  assert.match(unsuccessful.stderr, /does not have a successful matching receipt/);
  assert.equal(existsSync(join(output, "report.json")), false);
});

test("aggregation rejects saved command, raw output, and configuration mismatches", (t) => {
  const scenarios = [
    {
      expected: /invalid generation measurement/,
      mutate({ output }) {
        const path = join(output, "split", "stdout.json");
        const rows = JSON.parse(readFileSync(path, "utf8"));
        // Coercing "5" to 5 would still match the previously validated result.
        rows[1].avg_ts = String(rows[1].avg_ts);
        writeFileSync(path, JSON.stringify(rows));
      },
    },
    {
      expected: /saved command does not match the current configuration/,
      mutate({ output }) {
        const path = join(output, "split", "command.json");
        const command = JSON.parse(readFileSync(path, "utf8"));
        command.arguments[command.arguments.indexOf("-t") + 1] = "8";
        writeFileSync(path, JSON.stringify(command));
      },
    },
    {
      expected: /did not produce valid llama-bench JSON/,
      mutate({ output }) {
        writeFileSync(join(output, "split", "stdout.json"), "not json");
      },
    },
    {
      expected: /Saved benchmark plan does not match the current configuration/,
      mutate({ config }) {
        const value = JSON.parse(readFileSync(config, "utf8"));
        value.settings.threads = 8;
        writeFileSync(config, JSON.stringify(value));
      },
    },
  ];

  for (const scenario of scenarios) {
    const fixture = workspace(t);
    const output = join(fixture.directory, `output-${Math.random()}`);
    const full = invoke("--config", fixture.config, "--run", "--case", "direct", "--output", output);
    assert.equal(full.status, 0, full.stderr);
    const split = invoke("--config", fixture.config, "--run", "--case", "split", "--output", output);
    assert.equal(split.status, 0, split.stderr);
    scenario.mutate({ ...fixture, output });
    const aggregated = invoke("--config", fixture.config, "--aggregate", "--output", output);
    assert.equal(aggregated.status, 1);
    assert.match(aggregated.stderr, scenario.expected);
    assert.equal(existsSync(join(output, "report.json")), false);
  }
});

test("live mode rejects a layer assignment that differs from the plan", (t) => {
  const { directory, config } = workspace(t, { mismatch: true });
  const output = join(directory, "output");
  const result = invoke("--config", config, "--run", "--output", output);
  assert.equal(result.status, 1);
  assert.match(result.stderr, /assigned layer 20.*expected RPC0/);
  assert.equal(existsSync(join(output, "report.json")), false);
});

for (const field of ["devices", "tensor_split", "load_mode", "flash_attn", "repack"]) {
  test(`live mode rejects a missing reported ${field} setting`, (t) => {
    const { directory, config } = workspace(t, { resultFault: `missing:${field}` });
    const result = invoke("--config", config, "--run", "--output", join(directory, "output"));
    assert.equal(result.status, 1);
    assert.match(result.stderr, new RegExp(`unexpected or missing ${field} setting`));
  });

  test(`live mode rejects a mismatched reported ${field} setting`, (t) => {
    const { directory, config } = workspace(t, { resultFault: `mismatch:${field}` });
    const result = invoke("--config", config, "--run", "--output", join(directory, "output"));
    assert.equal(result.status, 1);
    assert.match(result.stderr, new RegExp(`unexpected or missing ${field} setting`));
  });
}

test("live mode accepts an omitted default-valued split mode", (t) => {
  const { directory, config } = workspace(t);
  const result = invoke("--config", config, "--run", "--output", join(directory, "output"));
  assert.equal(result.status, 0, result.stderr);
});

test("live mode rejects a mismatched default-valued split mode", (t) => {
  const { directory, config } = workspace(t, { resultFault: "mismatch:split_mode" });
  const result = invoke("--config", config, "--run", "--output", join(directory, "output"));
  assert.equal(result.status, 1);
  assert.match(result.stderr, /unexpected or missing split_mode setting/);
});

test("live mode rejects additional measurement rows", (t) => {
  const { directory, config } = workspace(t, { resultFault: "extra-row" });
  const result = invoke("--config", config, "--run", "--output", join(directory, "output"));
  assert.equal(result.status, 1);
  assert.match(result.stderr, /must report exactly two measurement rows/);
});

for (const [resultFault, expected] of [
  ["boolean-speed", /invalid prompt measurement/],
  ["array-speed", /invalid generation measurement/],
  ["negative-deviation", /invalid generation standard deviation/],
  ["extra-layer", /layers outside the plan/],
]) {
  test(`split evidence rejects ${resultFault} before writing a result`, (t) => {
    const { directory, config } = workspace(t, { resultFault });
    const output = join(directory, "output");
    const result = invoke("--config", config, "--run", "--case", "split", "--output", output);
    assert.equal(result.status, 1);
    assert.match(result.stderr, expected);
    assert.equal(existsSync(join(output, "split", "validated.json")), false);
    assert.equal(existsSync(join(output, "report.json")), false);
  });
}

test("live mode requires repack to be a JSON boolean", (t) => {
  const { directory, config } = workspace(t, { resultFault: "non-boolean-repack" });
  const result = invoke("--config", config, "--run", "--output", join(directory, "output"));
  assert.equal(result.status, 1);
  assert.match(result.stderr, /non-boolean repack setting/);
});

test("configuration rejects overlapping layers and needs exactly one baseline", (t) => {
  const { config } = workspace(t);
  const value = JSON.parse(readFileSync(config, "utf8"));
  value.cases[1].expected.layers.push({ from: 20, to: 20, device: "RPC1" });
  writeFileSync(config, JSON.stringify(value));
  const overlap = invoke("--config", config);
  assert.equal(overlap.status, 1);
  assert.match(overlap.stderr, /assigns layer 20 more than once/);

  value.cases[1].expected.layers.pop();
  value.cases[0].baseline = false;
  writeFileSync(config, JSON.stringify(value));
  const baseline = invoke("--config", config);
  assert.equal(baseline.status, 1);
  assert.match(baseline.stderr, /Exactly one benchmark case/);
});

test("configuration cannot override controlled settings and live output is immutable", (t) => {
  const { directory, config } = workspace(t);
  const output = join(directory, "existing");
  writeFileSync(output, "do not replace");
  const existing = invoke("--config", config, "--run", "--output", output);
  assert.equal(existing.status, 1);
  assert.match(existing.stderr, /new output directory/);
  assert.equal(readFileSync(output, "utf8"), "do not replace");

  const value = JSON.parse(readFileSync(config, "utf8"));
  value.cases[0].args.splice(value.cases[0].args.indexOf("--tensor-split"), 2);
  writeFileSync(config, JSON.stringify(value));
  const omittedTensorSplit = invoke("--config", config);
  assert.equal(omittedTensorSplit.status, 1);
  assert.match(omittedTensorSplit.stderr, /tensorSplit must be specified exactly once/);

  value.cases[0].args.push("--tensor-split", "1");
  value.cases[0].args.push("--repack", "1");
  writeFileSync(config, JSON.stringify(value));
  const override = invoke("--config", config);
  assert.equal(override.status, 1);
  assert.match(override.stderr, /cannot override controlled benchmark settings/);
});
