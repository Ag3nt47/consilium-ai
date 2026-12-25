#!/usr/bin/env node
// Writes down what Aurelia's own code makes of Consilium's cards, so the JavaScript copy of that
// translation (src/card-scene.mjs) can be held to it.
//
//   node scripts/aurelia-card-scenes.mjs ../Aurelia-HUD---Augmentation-Engine            write the fixture again
//   node scripts/aurelia-card-scenes.mjs ../Aurelia-HUD---Augmentation-Engine --check    exit 1 if it is out of date
//
// Aurelia owns the translation: `scene_from_card` in its `aurelia/spatial/cards.py`. Its
// repository also holds 32 cards exactly as Consilium's `parseWidget` emits them
// (`wire/scene/v1/fixtures/consilium-cards.json`, copied here by sync-aurelia-scene.mjs). This
// runs each of those cards through Aurelia's Python and records the scene, or the reason there is
// none, in tests/fixtures/aurelia-card-scenes.json. tests/card-scene.test.mjs then compares
// Consilium's own translation to it card by card.
//
// It needs a Python that has Aurelia's dependencies (pydantic). Name it in AURELIA_PYTHON;
// `python3` is tried otherwise. It only reads the Aurelia checkout.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cardStoryline } from "../src/card-scene.mjs";

const [aurelia, flag] = process.argv.slice(2);
if (!aurelia || (flag && flag !== "--check")) {
  console.error("Usage: node scripts/aurelia-card-scenes.mjs <path to the Aurelia repository> [--check]");
  process.exit(2);
}
const here = resolve(fileURLToPath(import.meta.url), "../..");
const repo = resolve(aurelia);
const cardsFile = join(repo, "wire/scene/v1/fixtures/consilium-cards.json");
const out = join(here, "tests/fixtures/aurelia-card-scenes.json");
const { cards } = JSON.parse(readFileSync(cardsFile, "utf8"));

// Each card with the storyline Consilium would send it under. Aurelia's Python does the rest.
const asked = cards.map((entry) => ({ storyline_id: cardStoryline(entry.card.id), card: entry.card }));
const BRIDGE = `
import json, sys
from aurelia.spatial.cards import CardError, scene_from_card
from aurelia.spatial.schema import SceneError

made = []
for entry in json.load(sys.stdin):
    try:
        made.append({"scene": scene_from_card(entry["card"], storyline_id=entry["storyline_id"])})
    except (CardError, SceneError) as error:
        made.append({"error": str(error)})
json.dump(made, sys.stdout, ensure_ascii=False)
`;
const made = JSON.parse(execFileSync(process.env.AURELIA_PYTHON || "python3", ["-c", BRIDGE], {
  cwd: repo,
  input: JSON.stringify(asked),
  encoding: "utf8",
  maxBuffer: 64 * 1024 * 1024,
  // Nothing here opens a window, but a Python that loads Qt on the way must not look for a display.
  env: { ...process.env, PYTHONPATH: repo, PYTHONDONTWRITEBYTECODE: "1", QT_QPA_PLATFORM: "offscreen" },
}));
if (made.length !== cards.length) throw new Error(`Aurelia answered for ${made.length} cards of ${cards.length}.`);

const fixture = {
  about: "What Aurelia's scene_from_card (aurelia/spatial/cards.py) makes of each card in aurelia-scene/consilium-cards.json, in order. Written by scripts/aurelia-card-scenes.mjs; do not edit by hand.",
  cards: cards.map((entry, index) => ({ id: entry.card.id, type: entry.card.type, state: entry.card.state, ...made[index] })),
};
const text = `${JSON.stringify(fixture, null, 2)}\n`;
if (flag === "--check") {
  if (!existsSync(out) || readFileSync(out, "utf8") !== text) {
    console.error("tests/fixtures/aurelia-card-scenes.json is out of date. Run this script without --check.");
    process.exit(1);
  }
  console.log(`Up to date: ${cards.length} cards.`);
} else {
  writeFileSync(out, text);
  const scenes = made.filter((entry) => entry.scene);
  console.log(`Wrote tests/fixtures/aurelia-card-scenes.json: ${cards.length} cards, ${scenes.filter((entry) => entry.scene.windows).length} with a window, ${scenes.filter((entry) => !entry.scene.windows).length} with a line only, ${made.length - scenes.length} not carried.`);
}
