// The demo says every card in it is ordinary widget data, drawn by the app like any card an AI
// sends. This holds it to that: each card in the script must pass the same check, and each
// button the demo presses must be one the model card really has.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import test from "node:test";
// The transpiler the frontend tests use; the privacy job runs without frontend dependencies.
let ts = null;
try { const imported = await import("typescript-ast"); ts = imported.default ?? imported; } catch (cause) { if (cause?.code !== "ERR_MODULE_NOT_FOUND") throw cause; }
import { parseWidget } from "../src/genui.mjs";

const options = { skip: !ts && "Runs in the frontend job with installed dependencies" };
let trexScript, TREX_TOUR, TREX_INTRO, TREX_OUTRO, TREX_TASKS;
if (ts) {
  const root = new URL("../src/", import.meta.url);
  const dir = mkdtempSync(join(tmpdir(), "consilium-demo-"));
  for (const name of ["demo-trex", "demo-trex-script"]) {
    const made = ts.transpileModule(readFileSync(new URL(`${name}.ts`, root), "utf8"), { compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 } }).outputText;
    writeFileSync(join(dir, `${name}.mjs`), made.replace('"./demo-trex.ts"', '"./demo-trex.mjs"'));
  }
  ({ trexScript, TREX_TOUR, TREX_INTRO, TREX_OUTRO, TREX_TASKS } = await import(pathToFileURL(join(dir, "demo-trex-script.mjs")).href));
}

const cards = (text) => [...text.matchAll(/```widget\n([\s\S]*?)\n```/g)].map((found) => parseWidget(found[1]));

test("every card in the demo passes the check every card passes", options, () => {
  const script = trexScript();
  let models = 0;
  for (const line of script) {
    for (const parsed of cards(line.text)) {
      assert.ok(parsed.ok, `${line.sender}: ${parsed.error}`);
      assert.ok(parsed.widget.data, `${line.sender}: "${parsed.widget.title}" has data the app refuses: ${parsed.widget.error ?? ""}`);
      if (parsed.widget.type === "model") models += 1;
    }
  }
  assert.equal(models, 6, "the model card is posted six times, each a newer version");
});

test("the model grows: boxes, then joints and movement, then sound, and never past the limits", options, () => {
  const versions = trexScript().flatMap((line) => cards(line.text)).filter((parsed) => parsed.widget.type === "model").map((parsed) => parsed.widget);
  assert.deepEqual(versions.map((widget) => widget.version), [1, 2, 3, 4, 5, 6]);
  assert.ok(new Set(versions.map((widget) => widget.id)).size === 1, "one card, newer versions");
  const [blockout, sculpt, rig, paint, sound, cartoon] = versions.map((widget) => widget.data);
  assert.equal(blockout.animations.length, 0);
  assert.ok(sculpt.parts.some((part) => part.shape === "loft") && sculpt.parts.some((part) => part.parent));
  assert.deepEqual(rig.animations.map((clip) => clip.name), ["Idle", "Walk", "Run", "Sneak", "Attack", "Roar", "Eat"]);
  assert.ok(paint.parts.some((part) => part.scenery) && paint.scene.sky && paint.scene.water);
  assert.equal(sound.sounds.length, 6);
  assert.ok(sound.music && sound.animations.some((clip) => clip.events.length));
  assert.equal(cartoon.style, "cartoon");
  assert.equal(paint.style, "realistic");
});

test("each beat of the tour delivers a line that exists and presses buttons the card has", options, () => {
  const script = trexScript();
  const versions = script.flatMap((line) => cards(line.text)).filter((parsed) => parsed.widget.type === "model").map((parsed) => parsed.widget.data);
  const toggles = ["Wireframe", "Cartoon", "Turn", "Sound", "Music", "Rest"];
  assert.deepEqual(TREX_TOUR.map((beat) => beat.line), script.map((_, index) => index), "the tour plays every line once, in order");
  let model = null;
  for (const beat of TREX_TOUR) {
    const posted = cards(script[beat.line].text).find((parsed) => parsed.widget.type === "model");
    if (posted) model = posted.widget.data;
    assert.equal(Boolean(beat.type), script[beat.line].sender === "human", `${beat.id}: only the person's lines are typed`);
    for (const step of beat.presses ?? []) {
      assert.ok(model, `${beat.id} presses a button before there is a model`);
      const clips = model.animations.map((clip) => clip.name);
      assert.ok(toggles.includes(step.press) || clips.includes(step.press), `${beat.id}: no "${step.press}" button on the card at that point`);
      if (step.press === "Sound") assert.ok(model.sounds.length);
      if (step.press === "Music") assert.ok(model.music);
    }
    assert.ok(beat.say.length > 20 && beat.voice > 0);
  }
  assert.ok(versions.length);
});

test("the opening and closing cards say what is scripted and where to get the app", options, () => {
  assert.match(TREX_INTRO.lines.join(" "), /real/);
  assert.match(TREX_INTRO.lines.join(" "), /scripted/);
  assert.match(TREX_OUTRO.lines.join(" "), /github\.com\/Ag3nt47\/consilium-ai/);
  assert.match(TREX_INTRO.say, /scripted/);
});

test("the demo's task board follows the script", options, () => {
  const script = trexScript();
  for (const [title, owner, take, done] of TREX_TASKS) {
    assert.ok(take < done && done <= script.length, title);
    assert.equal(script[done - 1].sender, owner, `${title} is finished by the message from its owner`);
  }
});
