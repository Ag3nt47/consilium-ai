// Which stages of the deployment roadmap may be worked on, by evidence and not by opinion:
//   node scripts/deployment-gates.mjs              every gate, and what it rests on
//   node scripts/deployment-gates.mjs --stage 4    ends with an error while that stage is closed
//   node scripts/deployment-gates.mjs --run        also runs the Node tests that are named
// A gate rests on named tests, on a figure in a saved measurement, or it says what is missing.
// The gates are in docs/deployment-gates.json. Rust tests are named and not run: CI runs them.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { sourceParser } from "./parse-source.mjs";
import { blank, textLanguage } from "./text-outline.mjs";

const ROOT = fileURLToPath(new URL("../", import.meta.url));
const read = (root, file) => (existsSync(resolve(root, file)) ? readFileSync(resolve(root, file), "utf8") : null);
const plain = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// The dependency-free privacy job can still check Rust and saved measurements.
// A missing parser must never let Node evidence through.
export function nodeParserAvailable() {
  try { sourceParser(); return true; }
  catch (error) {
    if (error.code !== "MODULE_NOT_FOUND") throw error;
    return false;
  }
}

// A gate names exactly one top-level test. Use the same syntax reader as the
// source outline so quoted examples, comments and nested calls cannot qualify.
// The runner still checks actual registration and runtime skips.
function nodeTestLine(text, name) {
  if (!nodeParserAvailable()) return null;
  const ts = sourceParser();
  const source = ts.createSourceFile("gate.mjs", text, ts.ScriptTarget.Latest);
  if (source.parseDiagnostics.length) return null;
  let line = null;
  for (const statement of source.statements) {
    if (!ts.isExpressionStatement(statement)) continue;
    const call = statement.expression;
    if (!ts.isCallExpression(call) || !ts.isIdentifier(call.expression) || call.expression.text !== "test") continue;
    const args = call.arguments;
    if (!args.length || !ts.isStringLiteral(args[0]) || args[0].text !== name) continue;
    if (line !== null || args.length < 2 || args.length > 3) return null;
    if (args.length === 3) {
      if (!ts.isObjectLiteralExpression(args[1])) return null;
      for (const option of args[1].properties) {
        if (!ts.isPropertyAssignment(option) || ts.isComputedPropertyName(option.name)) return null;
        if (["skip", "todo"].includes(option.name.text) && option.initializer.kind !== ts.SyntaxKind.FalseKeyword) return null;
      }
    }
    const callback = args.at(-1);
    if (ts.isArrowFunction(callback) || ts.isFunctionExpression(callback)) {
      const body = callback.body;
      if (ts.isBlock(body) && body.statements.every(ts.isEmptyStatement)) return null;
    } else if (!ts.isIdentifier(callback)) return null;
    line = source.getLineAndCharacterOfPosition(call.getStart(source)).line + 1;
  }
  return line;
}

/** Whether the file declares a named test without an explicit skip or TODO. */
export function hasTest(text, file, name) {
  if (text === null || !name?.trim()) return false;
  if (!file.endsWith(".rs")) return nodeTestLine(text, name) !== null;
  // Use the outline reader so examples in Rust strings and nested comments
  // cannot supply a test. Blank lines do not detach an ignore attribute.
  const { code, faults } = blank(text, textLanguage(file));
  if (faults.length) return false;
  const declaration = new RegExp(`^(?:async\\s+)?fn\\s+${plain(name)}\\s*\\(`);
  let test = false, ignored = false;
  // Read each leading attribute (even across lines), then the rest of the
  // line. Any intervening item consumes the attributes before it.
  for (const [line, attribute] of code.matchAll(/#\s*\[([^\]]*)\]|\S.*/g)) {
    if (attribute !== undefined) {
      test ||= /^(?:tokio::)?test(?:\s*\(.*\))?$/s.test(attribute.trim());
      ignored ||= /^\s*ignore\b/.test(attribute);
      continue;
    }
    if (test && !ignored && declaration.test(line)) return true;
    test = ignored = false;
  }
  return false;
}

const disabled = (item) => item.disabled || item.enabled === false;

// The retained split-model report has prompt and generation rates, each with a spread.
// Only the mean generation rate in the named row counts. A missing or ambiguous table
// needs review, even if the same digits happen to appear elsewhere in the report.
function matchesGenerationRates(text, { placement, baseline, value, atLeast }) {
  if (!text || !placement || !baseline || placement === baseline) return false;
  // Skip fenced examples and HTML comment blocks. A marker inside one
  // cannot start the other. Keep line boundaries between separate tables.
  let fence = "";
  let inComment = false;
  const lines = text.split(/\r\n?|\n/).map((line) => {
    const marker = /^ {0,3}(`{3,}|~{3,})/.exec(line)?.[1];
    if (fence) {
      if (marker?.startsWith(fence) && line.trim() === marker) fence = "";
      return "";
    }
    if (inComment || /^ {0,3}<!--/.test(line)) {
      inComment = !line.includes("-->");
      return "";
    }
    if (marker) {
      fence = marker;
      return "";
    }
    // Preserve code indentation so an indented example cannot become a table.
    return /^(?: {4}| {0,3}\t)/.test(line) ? line : line.trim();
  });
  const cells = (line) => line?.startsWith("|") && line.endsWith("|")
    ? line.slice(1, -1).split("|").map((part) => part.trim()) : [];
  const headings = lines.flatMap((line, i) => /^\|?\s*Placement\s*\|/.test(line) ? [i] : []);
  if (headings.length !== 1) return false;
  const start = headings[0];
  const header = cells(lines[start]);
  const rate = header.indexOf("Generation tok/s"), delta = header.indexOf("Generation vs direct");
  if (rate < 1 || delta < 1 || new Set(header).size !== header.length) return false;
  const separator = cells(lines[start + 1]);
  if (separator.length !== header.length || !separator.every((part) => /^:?-{3,}:?$/.test(part))) return false;
  const rates = new Map();
  // Markdown allows rows without a leading pipe. A malformed or unsupported
  // row must invalidate this table, never silently hide a conflicting rate.
  for (let i = start + 2; i < lines.length && lines[i].includes("|"); i++) {
    const row = cells(lines[i]);
    const name = row[0];
    if (!name || rates.has(name) || row.length !== header.length) return false;
    if ((row[delta] === "baseline") !== (name === baseline)) return false;
    const mean = /^(\d{1,9}(?:\.\d{1,6})?)\s*±\s*\d+(?:\.\d+)?$/.exec(row[rate])?.[1];
    if (!mean || Number(mean) <= 0) return false;
    rates.set(name, { mean, change: row[delta] });
  }
  const direct = rates.get(baseline);
  if (!direct || direct.mean !== atLeast || !rates.has(placement) || rates.get(placement).mean !== value) return false;
  // The baseline may come last. Match llama-split-benchmark.mjs's rounding
  // for the report, but keep the original means for the gate decision.
  for (const [name, { mean, change }] of rates) {
    if (name === baseline) continue;
    const percent = /^([+−-]?\d+\.\d)%$/.exec(change)?.[1];
    const expected = Math.round((Number(mean) / Number(direct.mean) - 1) * 1000) / 10;
    if (!percent || Number(percent.replace("−", "-")) !== expected) return false;
  }
  return true;
}

export function judge(gate, root = ROOT, run = null) {
  if (disabled(gate)) return { met: false, invalid: true, why: "This gate is disabled." };
  if (gate.open) return { met: false, why: gate.open };
  if (gate.measured) {
    const { source, value, atLeast, what } = gate.measured;
    if (typeof source !== "string" || !source.trim()) return { met: false, invalid: true, why: "No measurement report is named." };
    if (!matchesGenerationRates(read(root, source), gate.measured)) {
      return { met: false, invalid: true, why: `Check the placements, baseline, generation rates and percentage changes in ${source}.` };
    }
    return { met: Number(value) >= Number(atLeast), why: `Saved result of ${value} against ${atLeast} (${what}, ${source})` };
  }
  const evidence = [];
  for (const [file, name] of gate.tests ?? []) {
    const rust = file.endsWith(".rs");
    if (!hasTest(read(root, file), file, name)) return { met: false, invalid: true, why: `${file} has no active test “${name}”.` };
    if (run && !rust && !run(file, name, root)) return { met: false, invalid: true, why: `“${name}” in ${file} did not pass with all its subtests.` };
    const kind = rust ? "Rust declaration" : run ? "Node passed" : "Node declaration";
    evidence.push(`${kind} · ${file} · ${name}`);
  }
  return evidence.length ? { met: true, why: evidence.join("\n      ") } : { met: false, invalid: true, why: "No evidence is listed." };
}

/** A stage is open when all its gates are met and so is every stage it needs. */
export function stages(gates, root = ROOT, run = null) {
  const out = new Map();
  for (const [id, stage] of Object.entries(gates).sort(([a], [b]) => Number(a) - Number(b))) {
    const results = [];
    if (disabled(stage)) results.push({ gate: "Stage disabled", met: false, invalid: true, why: "This stage is disabled." });
    else if (!stage.gates?.length) results.push({ gate: "No gates", met: false, invalid: true, why: "No gates are listed." });
    else for (const gate of stage.gates) results.push({ gate: gate.gate, ...judge(gate, root, run) });
    const closed = (stage.needs ?? []).filter((need) => !out.get(need)?.open);
    out.set(id, { title: stage.title, results, closed, open: !closed.length && results.every((result) => result.met) });
  }
  return out;
}

// Node reports skipped and TODO cases as passes and may emit a passing file wrapper
// for zero matches. Read structured events, not TAP text or a zero exit code alone.
// Child results arrive before their parent, in test order.
export default async function* gateReporter(events) {
  let childrenPassed = true;
  for await (const { type, data } of events) {
    if (type !== "test:pass" && type !== "test:fail") continue;
    const passed = type === "test:pass" && data.skip === undefined && data.todo === undefined;
    if (data.nesting > 0) {
      childrenPassed &&= passed;
      continue;
    }
    yield JSON.stringify({ file: data.file, line: data.line, name: data.name, passed: passed && childrenPassed }) + "\n";
    childrenPassed = true;
  }
}

export function runTest(file, name, root = ROOT) {
  const text = read(root, file);
  const line = text && nodeTestLine(text, name);
  if (!line) return false;
  const path = realpathSync(resolve(root, file));
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT; // The gate tests themselves run inside node --test.
  const result = spawnSync(process.execPath, [
    "--test", "--test-reporter", import.meta.url, "--test-name-pattern", `^${plain(name)}$`, "--", path,
  ], { cwd: root, env, encoding: "utf8", timeout: 120_000 });
  if (result.error || result.status !== 0 || !result.stdout.trim()) return false;
  try {
    const matches = result.stdout.trim().split(/\r?\n/).map((row) => JSON.parse(row))
      .filter((test) => test.name === name && test.file === path);
    return matches.length === 1 && matches[0].line === line && matches[0].passed === true;
  } catch {
    return false;
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (!nodeParserAvailable()) {
    console.error("Cannot verify Node tests without typescript-ast. Run npm ci before checking deployment gates.");
    process.exit(1);
  }
  const args = process.argv.slice(2), at = args.indexOf("--stage"), wanted = at < 0 ? null : args[at + 1];
  const running = args.includes("--run");
  const all = stages(JSON.parse(read(ROOT, "docs/deployment-gates.json")), ROOT, running ? runTest : null);
  if (at >= 0 && !all.has(wanted)) { console.error(`Name a stage: ${[...all.keys()].join(", ")}`); process.exit(2); }
  console.log(running ? "Running named Node tests. Rust tests are checked by name only." : "Checking test declarations only. Use --run to run named Node tests.");
  console.log("Measurements come from saved reports. No hardware trials run here.");
  for (const [id, stage] of all) {
    if (wanted && id !== wanted) continue;
    console.log(`Stage ${id}, ${stage.title}: ${stage.open ? "open" : "closed"}${stage.closed.length ? ` (stage ${stage.closed.join(" and ")} comes first)` : ""}`);
    for (const { gate, met, why } of stage.results) console.log(`  [${met ? "x" : " "}] ${gate}\n      ${why}`);
    if (running && stage.results.some((result) => result.invalid)) process.exitCode = 1;
  }
  if (wanted && !all.get(wanted).open) process.exitCode = 1;
}
