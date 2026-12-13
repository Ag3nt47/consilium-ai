#!/usr/bin/env node
// Update Match: enforces cross-OS feature parity across macOS, Windows, and Linux.
//
// New UI features, Tauri commands, and release capabilities must ship on every OS unless
// explicitly justified in scripts/update-match.manifest.json as a genuine OS/hardware adapter.
//
//   node scripts/update-match.mjs            verify parity (exits 1 on any unregistered OS skew)
//   node scripts/update-match.mjs --report   print full cross-OS parity report and verify
//   node scripts/update-match.mjs --json     emit machine-readable JSON report

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const FRONTEND_OS_RE =
  /\bOS\s*[!=]==?\s*["'](?:mac|windows|linux)["']|\bnavigator\.(?:platform|userAgent)\b|\bprocess\.platform\b/g;
const RUST_OS_RE =
  /#\[cfg(?:_attr)?\([^)]*(?:macos|windows|linux|unix)[^)]*\)|cfg!\([^)]*(?:macos|windows|linux|unix)[^)]*\)/g;
const RUST_TEST_MOD_RE = /\n#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+/;

function walkFiles(dir, predicate, out = []) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      walkFiles(full, predicate, out);
    } else if (predicate(full, entry.name)) {
      out.push(full);
    }
  }
  return out.sort();
}

function toPosix(p) {
  return p.split("\\").join("/");
}

/** Strips trailing inline unit-test module and comments isn't needed for structural #[cfg] scan. */
function nonTestRustSource(text) {
  const match = RUST_TEST_MOD_RE.exec(text);
  return match ? text.slice(0, match.index) : text;
}

/** Extracts the `tauri::generate_handler![...]` body from lib.rs and checks for #[cfg] gates inside it. */
function inspectInvokeHandlers(libPath) {
  if (!existsSync(libPath)) {
    return { commands: [], gatedCommands: [], error: "Missing src-tauri/src/lib.rs" };
  }
  const text = readFileSync(libPath, "utf8");
  const marker = "tauri::generate_handler![";
  const start = text.indexOf(marker);
  if (start === -1) {
    return { commands: [], gatedCommands: [], error: "Could not find tauri::generate_handler![] in lib.rs" };
  }
  const end = text.indexOf("]", start + marker.length);
  if (end === -1) {
    return { commands: [], gatedCommands: [], error: "Unterminated tauri::generate_handler![] in lib.rs" };
  }
  const body = text.slice(start + marker.length, end);
  const lines = body.split(/\r?\n/).map((l) => l.trim()).filter((l) => l && !l.startsWith("//"));
  const gatedCommands = lines.filter((l) => /#\[cfg/.test(l));
  const commands = lines
    .filter((l) => !l.startsWith("#["))
    .map((l) => l.replace(/,$/, "").trim())
    .filter(Boolean);
  return { commands, gatedCommands, error: null };
}

export function analyzeParity(rootDir, manifest) {
  const root = resolve(rootDir);
  const errors = [];
  const frontendReport = [];
  const backendReport = [];
  const workflowReport = [];

  // 1. Frontend OS-gate audit (src/)
  const srcDir = join(root, "src");
  const feFiles = walkFiles(
    srcDir,
    (_full, name) => /\.(?:ts|tsx|mjs|js)$/.test(name) && !/\.test\./.test(name),
  );
  const seenFrontend = new Set();
  for (const full of feFiles) {
    const rel = toPosix(relative(root, full));
    const text = readFileSync(full, "utf8");
    const matches = text.match(FRONTEND_OS_RE) ?? [];
    if (!matches.length) continue;
    seenFrontend.add(rel);
    const rule = manifest.frontend?.[rel];
    if (!rule) {
      errors.push(
        `Frontend OS gate without parity manifest entry: ${rel} (${matches.length} occurrence(s): ${[...new Set(matches)].join(", ")}). Implement across all OSes instead of gating to one OS.`,
      );
      frontendReport.push({ file: rel, matches: matches.length, maxMatches: 0, status: "unregistered", reason: "" });
      continue;
    }
    if (matches.length > rule.maxMatches) {
      errors.push(
        `Frontend OS gate grew in ${rel}: found ${matches.length}, manifest allows ${rule.maxMatches}. Avoid adding OS-only UI branches; ship new features on macOS, Windows, and Linux together.`,
      );
      frontendReport.push({
        file: rel,
        matches: matches.length,
        maxMatches: rule.maxMatches,
        status: "exceeded",
        reason: rule.reason,
      });
      continue;
    }
    frontendReport.push({
      file: rel,
      matches: matches.length,
      maxMatches: rule.maxMatches,
      status: "ok",
      reason: rule.reason,
    });
  }
  for (const rel of Object.keys(manifest.frontend ?? {})) {
    if (!seenFrontend.has(rel)) {
      errors.push(`Stale frontend manifest entry (no OS checks remain): ${rel}`);
    }
  }

  // 2. Backend Rust OS-gate and invoke_handler audit (src-tauri/src/)
  const rustDir = join(root, "src-tauri", "src");
  const rsFiles = walkFiles(rustDir, (_full, name) => name.endsWith(".rs") && !name.endsWith("_tests.rs"));
  const seenBackend = new Set();
  for (const full of rsFiles) {
    const rel = toPosix(relative(root, full));
    const text = nonTestRustSource(readFileSync(full, "utf8"));
    const matches = text.match(RUST_OS_RE) ?? [];
    if (!matches.length) continue;
    seenBackend.add(rel);
    const reason = manifest.backend?.osFiles?.[rel];
    if (!reason) {
      errors.push(
        `Backend OS gate in unregistered file: ${rel} (${matches.length} cfg/cfg! check(s)). Add matching cross-OS implementations or register genuine OS adapters in scripts/update-match.manifest.json.`,
      );
      backendReport.push({ file: rel, checks: matches.length, status: "unregistered", reason: "" });
    } else {
      backendReport.push({ file: rel, checks: matches.length, status: "ok", reason });
    }
  }
  for (const rel of Object.keys(manifest.backend?.osFiles ?? {})) {
    if (!existsSync(join(root, rel))) {
      errors.push(`Stale backend manifest entry (file missing): ${rel}`);
    } else if (!seenBackend.has(rel)) {
      errors.push(`Stale backend manifest entry (no non-test OS checks remain): ${rel}`);
    }
  }

  const invokeCheck = inspectInvokeHandlers(join(root, "src-tauri", "src", "lib.rs"));
  if (invokeCheck.error) {
    errors.push(invokeCheck.error);
  }
  if (invokeCheck.gatedCommands.length) {
    errors.push(
      `Tauri commands must be registered across all OSes (with runtime stubs where hardware differs): ${invokeCheck.gatedCommands.join(", ")}`,
    );
  }

  // 3. CI / Release workflow OS coverage
  for (const [wf, oses] of Object.entries(manifest.requiredWorkflowOses ?? {})) {
    const wfPath = join(root, ".github", "workflows", wf);
    if (!existsSync(wfPath)) {
      errors.push(`Missing workflow required for OS parity: .github/workflows/${wf}`);
      workflowReport.push({ workflow: wf, missing: oses, status: "missing" });
      continue;
    }
    const wfText = readFileSync(wfPath, "utf8");
    const missing = oses.filter((os) => !wfText.includes(os));
    if (missing.length) {
      errors.push(`Workflow .github/workflows/${wf} is missing target OS(es): ${missing.join(", ")}`);
      workflowReport.push({ workflow: wf, missing, status: "incomplete" });
    } else {
      workflowReport.push({ workflow: wf, missing: [], status: "ok" });
    }
  }

  return {
    ok: errors.length === 0,
    errors,
    frontend: frontendReport,
    backend: backendReport,
    commandsCount: invokeCheck.commands.length,
    workflows: workflowReport,
  };
}

function main() {
  const args = new Set(process.argv.slice(2));
  const scriptDir = fileURLToPath(new URL(".", import.meta.url));
  const rootDir = resolve(scriptDir, "..");
  const manifestPath = join(scriptDir, "update-match.manifest.json");
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  const result = analyzeParity(rootDir, manifest);

  if (args.has("--json")) {
    console.log(JSON.stringify(result, null, 2));
    process.exit(result.ok ? 0 : 1);
  }

  if (args.has("--report")) {
    console.log("Update Match — Cross-OS Parity Report (macOS, Windows, Linux)");
    console.log(`  Shared Tauri commands registered on all OSes: ${result.commandsCount}`);
    console.log(`  Frontend OS-specific checks (${result.frontend.length} file(s)):`);
    for (const item of result.frontend) {
      console.log(`    - ${item.file} (${item.matches}/${item.maxMatches}) [${item.status}]: ${item.reason}`);
    }
    console.log(`  Backend OS adapters (${result.backend.length} file(s)):`);
    for (const item of result.backend) {
      console.log(`    - ${item.file} (${item.checks} cfg check(s)) [${item.status}]: ${item.reason}`);
    }
    console.log("  CI / Release workflows:");
    for (const wf of result.workflows) {
      console.log(`    - ${wf.workflow}: ${wf.status}${wf.missing.length ? ` (missing ${wf.missing.join(", ")})` : ""}`);
    }
  }

  if (!result.ok) {
    console.error(`update-match: ${result.errors.length} cross-OS parity issue(s) found:\n`);
    for (const err of result.errors) {
      console.error(`  - ${err}`);
    }
    process.exit(1);
  }

  console.log(
    `update-match: OK (${result.commandsCount} shared Tauri commands, ${result.frontend.length} frontend OS check files, ${result.backend.length} backend OS adapters, all 3 OS workflows verified).`,
  );
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
