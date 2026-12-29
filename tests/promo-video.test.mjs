import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { parseWidget } from "../src/genui.mjs";
import { SCENES, allWidgets } from "../tools/promo-video/content.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("the demo plays a conversation the page supplies as scene=script", () => {
  const demo = read("src/demo.ts");
  assert.match(demo, /params\.get\("scene"\) === "script"/);
  assert.match(demo, /__consiliumDemoScene/);
  // Its lines are stamped as they arrive and join what the waiting list reads, so a request that is
  // approved while the script plays stops being listed.
  assert.match(demo, /givenDemo \? \{ \.\.\.scripted, ts: Date\.now\(\) \}/);
  assert.match(demo, /if \(givenDemo\) liveSaid\.push\(event\)/);
  // The parts of the app the recording opens have a stand-in, so none of them throws in a browser.
  assert.match(demo, /bluetoothStatus: async/);
  assert.match(demo, /ethernetRecoveryStatus: async/);
});

test("every card in the promo video's script passes the app's own checks", () => {
  const cards = allWidgets();
  assert.ok(cards.length >= 20, `only ${cards.length} cards found`);
  for (const { scene, source } of cards) {
    const result = parseWidget(source);
    assert.ok(result.ok, `${scene}/${JSON.parse(source).widget_id}: ${result.error}`);
  }
});

test("the promo script's command results name the command box they answer", () => {
  for (const [name, scene] of Object.entries(SCENES)) {
    scene.script.forEach((line, index) => {
      const ref = /\(command ref build-(\d+)#0\)/.exec(line.text);
      if (!ref) return;
      const asked = scene.script[Number(ref[1]) - 101];
      assert.ok(asked && /```(bash|sh|powershell|shell)/.test(asked.text), `${name} line ${index} answers a line with no command box`);
      assert.ok(Number(ref[1]) - 101 < index, `${name} line ${index} answers a later line`);
    });
  }
});

test("every spoken line of the promo video has words to say and to show", () => {
  const { lines } = JSON.parse(read("tools/promo-video/narration.json"));
  const scenes = read("tools/promo-video/scenes.mjs");
  for (const [id, line] of Object.entries(lines)) {
    assert.ok(line.say && line.text, `${id} is missing its words`);
    assert.ok(scenes.includes(`beat("${id}"`), `${id} is never spoken in a scene`);
  }
});

test("the README opens with the animated title, and the file it names is there", () => {
  const readme = read("README.md");
  assert.match(readme.split("\n")[0], /docs\/media\/consilium-intro\.gif/);
  assert.ok(existsSync(new URL("../docs/media/consilium-intro.gif", import.meta.url)));
  assert.match(read("tools/readme-intro/build-intro.mjs"), /consilium-intro\.gif/);
});

test("the thumbnail page takes nothing from its address and writes no HTML from what it is given", () => {
  const page = read("tools/promo-video/thumbnail.html");
  assert.doesNotMatch(page, /location\.|URLSearchParams|insertAdjacentHTML|innerHTML|document\.write/);
  assert.match(page, /window\.draw = /);
  assert.match(read("tools/promo-video/thumbnail.mjs"), /window\.draw\(given\)/);
});
