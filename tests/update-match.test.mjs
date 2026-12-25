import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { analyzeParity } from "../scripts/update-match.mjs";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));

function makeFixtureRepo() {
  const dir = mkdtempSync(join(tmpdir(), "update-match-"));
  mkdirSync(join(dir, "src"), { recursive: true });
  mkdirSync(join(dir, "src-tauri", "src"), { recursive: true });
  mkdirSync(join(dir, ".github", "workflows"), { recursive: true });
  writeFileSync(
    join(dir, "src-tauri", "src", "lib.rs"),
    "pub fn run() { tauri::Builder::default().invoke_handler(tauri::generate_handler![ping,]); }\n",
  );
  writeFileSync(join(dir, ".github", "workflows", "ci.yml"), "os: [ubuntu-22.04, macos-15-intel, windows-latest]\n");
  writeFileSync(join(dir, ".github", "workflows", "release.yml"), "os: [macos-15-intel, windows-latest, ubuntu-22.04]\n");
  return dir;
}

const baseManifest = {
  requiredWorkflowOses: {
    "ci.yml": ["ubuntu-22.04", "macos-15-intel", "windows-latest"],
    "release.yml": ["macos-15-intel", "windows-latest", "ubuntu-22.04"],
  },
  frontend: {},
  backend: { osFiles: {}, maxChecks: {} },
  pendingPorts: { frontend: {}, backend: {} },
};

test("repository passes Update Match cross-OS parity check", () => {
  const manifest = JSON.parse(readFileSync(join(rootDir, "scripts", "update-match.manifest.json"), "utf8"));
  const result = analyzeParity(rootDir, manifest);
  assert.equal(result.ok, true, `Expected parity pass, got errors:\n${result.errors.join("\n")}`);
});

test("unified update control in App.tsx is no longer gated to macOS only", () => {
  const app = readFileSync(join(rootDir, "src", "App.tsx"), "utf8");
  assert.doesNotMatch(app, /ONE_UPDATE_CONTROL\s*=\s*OS\s*===\s*["']mac["']/);
  assert.match(app, /const oneUpdate = updateControl\(/);
});

test("detects an unregistered Mac-only UI feature gate", () => {
  const dir = makeFixtureRepo();
  try {
    writeFileSync(join(dir, "src", "Feature.tsx"), 'export const show = OS === "mac";\n');
    const result = analyzeParity(dir, baseManifest);
    assert.equal(result.ok, false);
    assert.match(result.errors[0], /src\/Feature\.tsx/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("detects a new Mac-only feature inside an already registered file", () => {
  const dir = makeFixtureRepo();
  try {
    writeFileSync(join(dir, "src", "Feature.tsx"), 'export const existing = OS === "mac";\nexport const added = OS === "mac";\n');
    const manifest = structuredClone(baseManifest);
    manifest.frontend["src/Feature.tsx"] = { maxMatches: 1, reason: "Existing platform adapter." };
    const result = analyzeParity(dir, manifest);
    assert.equal(result.ok, false);
    assert.ok(result.errors.some((error) => error.includes("Frontend OS gate grew in src/Feature.tsx")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("keeps an unfinished cross-OS port visible when it has a linked task", () => {
  const dir = makeFixtureRepo();
  try {
    writeFileSync(join(dir, "src", "Feature.tsx"), 'export const existing = OS === "mac";\nexport const added = OS === "mac";\n');
    const manifest = structuredClone(baseManifest);
    manifest.frontend["src/Feature.tsx"] = { maxMatches: 1, reason: "Existing platform adapter." };
    manifest.pendingPorts.frontend["src/Feature.tsx"] = {
      maxMatches: 2,
      task: "#225",
      reason: "Windows and Linux port is tracked on the council board.",
    };
    const result = analyzeParity(dir, manifest);
    assert.equal(result.ok, true, result.errors.join("\n"));
    assert.deepEqual(result.gaps, [{
      area: "frontend",
      file: "src/Feature.tsx",
      task: "#225",
      reason: "Windows and Linux port is tracked on the council board.",
    }]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("detects an unregistered backend OS gate and gated Tauri command", () => {
  const dir = makeFixtureRepo();
  try {
    writeFileSync(
      join(dir, "src-tauri", "src", "mac_feature.rs"),
      '#[cfg(target_os = "macos")]\npub fn only_mac() {}\n',
    );
    writeFileSync(
      join(dir, "src-tauri", "src", "lib.rs"),
      'pub fn run() { tauri::Builder::default().invoke_handler(tauri::generate_handler![#[cfg(target_os = "macos")] only_mac,]); }\n',
    );
    const result = analyzeParity(dir, baseManifest);
    assert.equal(result.ok, false);
    assert.ok(result.errors.some((e) => e.includes("src-tauri/src/mac_feature.rs")));
    assert.ok(result.errors.some((e) => e.includes("Tauri commands must be registered across all OSes")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("detects a new backend OS gate inside an already registered adapter", () => {
  const dir = makeFixtureRepo();
  try {
    writeFileSync(join(dir, "src-tauri", "src", "adapter.rs"), '#[cfg(target_os = "macos")]\npub fn existing() {}\n#[cfg(target_os = "macos")]\npub fn added() {}\n');
    const manifest = structuredClone(baseManifest);
    manifest.backend.osFiles["src-tauri/src/adapter.rs"] = "Existing platform adapter.";
    manifest.backend.maxChecks["src-tauri/src/adapter.rs"] = 1;
    const result = analyzeParity(dir, manifest);
    assert.equal(result.ok, false);
    assert.ok(result.errors.some((error) => error.includes("Backend OS gate grew in src-tauri/src/adapter.rs")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("detects a production OS gate after an inline Rust test module", () => {
  const dir = makeFixtureRepo();
  try {
    writeFileSync(
      join(dir, "src-tauri", "src", "adapter.rs"),
      '#[cfg(windows)]\npub fn existing() {}\n#[cfg(test)]\nmod tests {}\n#[cfg(target_os = "macos")]\npub fn added() {}\n',
    );
    const manifest = structuredClone(baseManifest);
    manifest.backend.osFiles["src-tauri/src/adapter.rs"] = "Existing platform adapter.";
    manifest.backend.maxChecks["src-tauri/src/adapter.rs"] = 1;
    const result = analyzeParity(dir, manifest);
    assert.equal(result.ok, false);
    assert.ok(result.errors.some((error) => error.includes("Backend OS gate grew in src-tauri/src/adapter.rs")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("release preflight runs Update Match before installer preparation", () => {
  const workflow = readFileSync(join(rootDir, ".github", "workflows", "release.yml"), "utf8");
  const parity = workflow.indexOf("node scripts/update-match.mjs");
  const prepare = workflow.indexOf('id: v');
  assert.ok(parity >= 0 && parity < prepare, "release prepare must run Update Match before creating a draft or building installers");
});

// 0.4.0 published linuxdeploy's AppImage under Consilium's name: `find | head -1` met it first.
test("a release copies only Consilium's own file for its version, or stops", { skip: process.platform === "win32" && "needs a POSIX shell" }, () => {
  const workflow = readFileSync(join(rootDir, ".github", "workflows", "release.yml"), "utf8");
  const step = workflow.slice(workflow.indexOf("- name: Collect named installers"));
  const script = step.slice(step.indexOf("set -euo pipefail"), step.indexOf('if [ "$PREVIEW"')).replace(/^ {10}/gm, "");
  const dir = mkdtempSync(join(tmpdir(), "consilium-release-"));
  try {
    writeFileSync(join(dir, "package.json"), JSON.stringify({ version: "1.2.3" }));
    const run = (os) => spawnSync("bash", ["-c", script], { cwd: dir, env: { ...process.env, RUNNER_OS: os }, encoding: "utf8" });
    const bundle = join(dir, "src-tauri", "target", "release", "bundle");
    mkdirSync(join(bundle, "appimage"), { recursive: true });
    for (const name of ["linuxdeploy-x86_64.AppImage", "Consilium_1.2.2_amd64.AppImage"]) writeFileSync(join(bundle, "appimage", name), "a tool");
    const missing = run("Linux");
    assert.equal(missing.status, 1, missing.stderr);
    assert.match(missing.stdout, /expected exactly one bundle named Consilium_1\.2\.3_amd64\.AppImage, found: none/);
    for (const [os, names] of [
      ["Linux", ["Consilium_1.2.3_amd64.AppImage", "Consilium_1.2.3_amd64.deb", "Consilium-1.2.3-1.x86_64.rpm"]],
      ["macOS", ["Consilium_1.2.3_universal.dmg"]],
      ["Windows", ["Consilium_1.2.3_x64-setup.exe"]],
    ]) {
      for (const name of names) writeFileSync(join(bundle, "appimage", name), name);
      const done = run(os);
      assert.equal(done.status, 0, done.stdout + done.stderr);
    }
    assert.equal(readFileSync(join(dir, "oneclick", "Consilium-Linux-x86_64.AppImage"), "utf8"), "Consilium_1.2.3_amd64.AppImage");
    mkdirSync(join(bundle, "old"));
    writeFileSync(join(bundle, "old", "Consilium_1.2.3_amd64.AppImage"), "a second one");
    assert.equal(run("Linux").status, 1, "two files of that name are not a choice to make here");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("detects missing OS in CI workflow", () => {
  const dir = makeFixtureRepo();
  try {
    writeFileSync(join(dir, ".github", "workflows", "ci.yml"), "os: [ubuntu-22.04, macos-15-intel]\n");
    const result = analyzeParity(dir, baseManifest);
    assert.equal(result.ok, false);
    assert.ok(result.errors.some((e) => e.includes("windows-latest")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
