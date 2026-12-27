#!/usr/bin/env node
// Copies Aurelia's Scene v1 contract and its fixtures into Consilium, unchanged.
//
//   node scripts/sync-aurelia-scene.mjs ../Aurelia-HUD---Augmentation-Engine
//
// Aurelia owns the contract. Consilium keeps a copy so it can check a scene without Aurelia
// installed; this is the only way that copy should change.
import { cpSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const aurelia = process.argv[2];
if (!aurelia) {
  console.error("Usage: node scripts/sync-aurelia-scene.mjs <path to the Aurelia repository>");
  process.exit(2);
}
const here = resolve(fileURLToPath(import.meta.url), "../..");
const from = join(resolve(aurelia), "wire/scene/v1");
const schema = JSON.parse(readFileSync(join(from, "schemas/scene.schema.json"), "utf8"));
const header = [
  "// Aurelia's Scene v1 contract, copied unchanged from the Aurelia repository:",
  "// wire/scene/v1/schemas/scene.schema.json. Aurelia owns it. Do not edit it here: change it",
  "// there, then copy it again with `node scripts/sync-aurelia-scene.mjs <path to Aurelia>`.",
].join("\n");
writeFileSync(join(here, "src/aurelia-scene-schema.mjs"), `${header}\nexport default ${JSON.stringify(schema, null, 2)};\n`);
const fixtures = join(here, "tests/fixtures/aurelia-scene");
rmSync(fixtures, { recursive: true, force: true });
cpSync(join(from, "fixtures"), fixtures, { recursive: true });
console.log("Copied the Scene v1 schema and fixtures from", from);
