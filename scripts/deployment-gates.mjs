// Which stages of the deployment roadmap may be worked on, by evidence and not by opinion:
//   node scripts/deployment-gates.mjs              every gate, and what it rests on
//   node scripts/deployment-gates.mjs --stage 4    ends with an error while that stage is closed
//   node scripts/deployment-gates.mjs --run        also runs the Node tests that are named
// A gate rests on named tests, on a figure in a saved measurement, or it says what is missing.
// The gates are in docs/deployment-gates.json. Rust tests are named and not run: CI runs them.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL("../", import.meta.url));
const read = (root, file) => (existsSync(resolve(root, file)) ? readFileSync(resolve(root, file), "utf8") : null);
const plain = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Whether `file` holds a test of that name that is not switched off. */
export function hasTest(text, file, name) {
  if (text === null) return false;
  if (!file.endsWith(".rs")) return new RegExp(`^test\\("${plain(name)}"`, "m").test(text);
  const found = new RegExp(`((?:^[ \\t]*(?:#\\[.*\\]|//.*)\\r?\\n)+)[ \\t]*(?:async )?fn ${plain(name)}\\(`, "m").exec(text);
  return Boolean(found) && /#\[(?:tokio::)?test/.test(found[1]) && !/#\[ignore/.test(found[1]);
}

export function judge(gate, root = ROOT, run = null) {
  if (gate.open) return { met: false, why: gate.open };
  if (gate.measured) {
    const { source, value, atLeast, what } = gate.measured, text = read(root, source);
    if (!text?.includes(value) || !text.includes(atLeast)) return { met: false, why: `The figures are not in ${source}.` };
    return { met: Number(value) >= Number(atLeast), why: `${value} against ${atLeast} (${what}; ${source})` };
  }
  for (const [file, name] of gate.tests ?? []) {
    if (!hasTest(read(root, file), file, name)) return { met: false, why: `${file} has no test “${name}” that runs.` };
    if (run && !file.endsWith(".rs") && !run(file, name)) return { met: false, why: `${file}: “${name}” fails.` };
  }
  return gate.tests?.length ? { met: true, why: gate.tests.map(([file, name]) => `${file}: ${name}`).join("; ") } : { met: false, why: "The gate rests on nothing." };
}

/** A stage is open when all its gates are met and so is every stage it needs. */
export function stages(gates, root = ROOT, run = null) {
  const out = new Map();
  for (const [id, stage] of Object.entries(gates).sort(([a], [b]) => Number(a) - Number(b))) {
    const results = stage.gates.map((gate) => ({ gate: gate.gate, ...judge(gate, root, run) }));
    const closed = (stage.needs ?? []).filter((need) => !out.get(need)?.open);
    out.set(id, { title: stage.title, results, closed, open: !closed.length && results.every((result) => result.met) });
  }
  return out;
}

function runTest(file, name) {
  return spawnSync(process.execPath, ["--test", "--test-name-pattern", `^${plain(name)}$`, file], { cwd: ROOT, stdio: "ignore", timeout: 120_000 }).status === 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2), at = args.indexOf("--stage"), wanted = at < 0 ? null : args[at + 1];
  const all = stages(JSON.parse(read(ROOT, "docs/deployment-gates.json")), ROOT, args.includes("--run") ? runTest : null);
  if (at >= 0 && !all.has(wanted)) { console.error(`Name a stage: ${[...all.keys()].join(", ")}`); process.exit(2); }
  for (const [id, stage] of all) {
    if (wanted && id !== wanted) continue;
    console.log(`Stage ${id}, ${stage.title}: ${stage.open ? "open" : "closed"}${stage.closed.length ? ` (stage ${stage.closed.join(" and ")} comes first)` : ""}`);
    for (const { gate, met, why } of stage.results) console.log(`  [${met ? "x" : " "}] ${gate}\n      ${why}`);
  }
  if (wanted && !all.get(wanted).open) process.exitCode = 1;
}
