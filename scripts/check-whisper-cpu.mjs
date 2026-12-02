import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";

const profile = process.argv[2];
assert.ok(profile === "debug" || profile === "release", "Choose a Cargo debug or release profile.");

const root = new URL(`../src-tauri/target/${profile}/build/`, import.meta.url);
const crate = "whisper-rs-sys";
const entries = await readdir(root, { withFileTypes: true });
const builds = entries.filter((entry) => entry.isDirectory() && entry.name.startsWith(`${crate}-`))
  .map((entry) => entry.name);
if (entries.some((entry) => entry.isDirectory() && entry.name === crate)) {
  const hashes = await readdir(new URL(`${crate}/`, root), { withFileTypes: true });
  builds.push(...hashes.filter((entry) => entry.isDirectory()).map((entry) => `${crate}/${entry.name}`));
}
// x86-64-v3 on (matches the runtime check in transcription.rs); host-specific and
// AVX-512/AMX paths off, so the installer never depends on the build runner's CPU.
const expected = {
  GGML_SSE42: "ON", GGML_AVX: "ON", GGML_AVX2: "ON", GGML_BMI2: "ON", GGML_FMA: "ON", GGML_F16C: "ON",
  GGML_NATIVE: "OFF", GGML_AVX_VNNI: "OFF", GGML_AVX512: "OFF", GGML_AVX512_VBMI: "OFF",
  GGML_AVX512_VNNI: "OFF", GGML_AVX512_BF16: "OFF",
  GGML_AMX_TILE: "OFF", GGML_AMX_INT8: "OFF", GGML_AMX_BF16: "OFF",
};
let checked = 0;
for (const build of builds) {
  const file = new URL(`${build}/out/build/CMakeCache.txt`, root);
  const cache = await readFile(file, "utf8").catch((error) => {
    if (error.code === "ENOENT") return null;
    throw error;
  });
  if (cache === null) continue;
  const values = new Map(Array.from(cache.matchAll(/^(GGML_\w+):\w+=(\w+)\r?$/gm),
    ([, flag, value]) => [flag, value]));
  for (const [flag, value] of Object.entries(expected)) {
    assert.equal(values.get(flag), value, `${build} must build Whisper with ${flag}=${value}`);
  }
  checked++;
}
assert.ok(checked, `No native Whisper CMake configuration found for Cargo ${profile}.`);
console.log(`Verified the x86-64-v3 Whisper CPU settings in ${checked} Cargo ${profile} build(s).`);
