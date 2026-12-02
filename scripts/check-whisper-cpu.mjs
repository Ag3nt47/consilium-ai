import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";

const profile = process.argv[2];
assert.ok(profile === "debug" || profile === "release", "Choose a Cargo debug or release profile.");

const root = new URL(`../src-tauri/target/${profile}/build/`, import.meta.url);
const builds = (await readdir(root)).filter((entry) => entry.startsWith("whisper-rs-sys-"));
const flagNames = [
  "GGML_NATIVE", "GGML_SSE42", "GGML_AVX", "GGML_AVX2", "GGML_AVX_VNNI",
  "GGML_AVX512", "GGML_AVX512_VBMI", "GGML_AVX512_VNNI", "GGML_AVX512_BF16",
  "GGML_BMI2", "GGML_FMA", "GGML_F16C", "GGML_AMX_TILE", "GGML_AMX_INT8", "GGML_AMX_BF16",
];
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
  for (const flag of flagNames) {
    assert.equal(values.get(flag), "OFF", `${build} must build Whisper with ${flag}=OFF`);
  }
  checked++;
}
assert.ok(checked, `No native Whisper CMake configuration found for Cargo ${profile}.`);
console.log(`Verified the portable Whisper CPU settings in ${checked} Cargo ${profile} build(s).`);
