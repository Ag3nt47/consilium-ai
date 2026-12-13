import assert from "node:assert/strict";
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
  backend: { osFiles: {} },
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
