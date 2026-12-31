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
import { FACE_MOODS, filmCast, indexWidgets, parseWidget } from "../src/genui.mjs";

const options = { skip: !ts && "Runs in the frontend job with installed dependencies" };
let trexScript, TREX_TOUR, TREX_INTRO, TREX_OUTRO, TREX_TASKS, ANIME_DEMO, ANIME_CHANGE, filmAt;
if (ts) {
  const root = new URL("../src/", import.meta.url);
  const dir = mkdtempSync(join(tmpdir(), "consilium-demo-"));
  for (const name of ["demo-trex", "demo-trex-script", "demo-anime", "demo-anime-script"]) {
    const made = ts.transpileModule(readFileSync(new URL(`${name}.ts`, root), "utf8"), { compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 } }).outputText;
    writeFileSync(join(dir, `${name}.mjs`), made.replace(/"\.\/(demo-[a-z]+)\.ts"/g, '"./$1.mjs"'));
  }
  ({ trexScript, TREX_TOUR, TREX_INTRO, TREX_OUTRO, TREX_TASKS } = await import(pathToFileURL(join(dir, "demo-trex-script.mjs")).href));
  ({ ANIME_DEMO, ANIME_CHANGE, filmAt } = await import(pathToFileURL(join(dir, "demo-anime-script.mjs")).href));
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
  assert.match(TREX_OUTRO.lines.join(" "), /your Consilium release page/);
  assert.doesNotMatch(TREX_OUTRO.lines.join(" "), /github\.com\//i);
  assert.match(TREX_INTRO.say, /scripted/);
});

test("the demo's task board follows the script", options, () => {
  const script = trexScript();
  for (const [title, owner, take, done] of TREX_TASKS) {
    assert.ok(take < done && done <= script.length, title);
    assert.equal(script[done - 1].sender, owner, `${title} is finished by the message from its owner`);
  }
});

// The anime demo makes the same promises, with several model cards and a film made of them.

const animeCards = () => ANIME_DEMO.script().flatMap((line) => cards(line.text));
const asMessages = () => ANIME_DEMO.script().map((line, index) => ({ id: `m${index}`, sender: line.sender, kind: "message", text: line.text, ts: index + 1 }));

test("every card in the anime demo passes the check every card passes", options, () => {
  for (const parsed of animeCards()) {
    assert.ok(parsed.ok, parsed.error);
    assert.ok(parsed.widget.data, `"${parsed.widget.title}" has data the app refuses: ${parsed.widget.error ?? ""}`);
  }
  assert.deepEqual(animeCards().filter((parsed) => parsed.widget.type === "model").map((parsed) => parsed.widget.id), ["anime-emi", "anime-pico", "anime-taku", "anime-cove", "anime-lamproom", "anime-boat"]);
});

test("the film grows from a pencil storyboard to picture and sound, and the last change is an edit", options, () => {
  const films = animeCards().filter((parsed) => parsed.widget.type === "film").map((parsed) => parsed.widget);
  assert.deepEqual(films.map((film) => film.version), [1, 2, 3, 4, 5]);
  const [board, animatic, animation, look, sound] = films.map((film) => film.data);
  const moves = (film) => film.shots.some((shot) => shot.camera.from.length > 1), acts = (film) => film.shots.some((shot) => shot.actors.some((actor) => actor.acts.length > 1));
  assert.deepEqual([board, animatic, animation, look, sound].map((film) => film.sketch), [true, true, false, false, false]);
  assert.deepEqual([board, animatic, animation].map(moves), [false, true, true]);
  assert.deepEqual([animatic, animation].map(acts), [false, true]);
  assert.deepEqual([animation, look].map((film) => film.shots.some((shot) => shot.effects.length)), [false, true]);
  assert.ok(!look.music && !look.sounds.length && sound.music && sound.shots.some((shot) => shot.sounds.length));
  assert.ok(sound.shots.length >= 8 && sound.seconds >= 45 && sound.seconds <= 90);
  // The finished film: the edit has been applied, and everyone in it is a card of the conversation.
  const index = indexWidgets(asMessages());
  assert.equal(index.latest.get("anime-film").version, 6);
  const finished = parseWidget(index.sources.get("anime-film@6")).widget.data;
  const said = finished.shots.flatMap((shot) => shot.say.filter((line) => line.who).map((line) => [line.who, line.text]));
  assert.deepEqual(said.at(-1), ["pico", "I remember now. You shine for someone."]);
  assert.match(ANIME_CHANGE, /Pico the last line/);
  const same = (film) => JSON.stringify(film.shots.filter((shot) => shot.id !== "home"));
  assert.equal(same(finished), same(sound), "the edit changes one shot");
  for (const member of filmCast(finished, index)) assert.equal(member.reason, "", member.id);
  assert.equal(filmAt("sound").cast.length, 6);
});

test("what each character does in the film is a movement its card has, and it holds parts that exist", options, () => {
  const models = new Map(animeCards().filter((parsed) => parsed.widget.type === "model").map((parsed) => [parsed.widget.id, parsed.widget.data]));
  const film = animeCards().filter((parsed) => parsed.widget.type === "film").at(-1).widget.data;
  const model = (who) => models.get(film.cast.find((member) => member.id === who).widget);
  for (const shot of film.shots) for (const actor of shot.actors) {
    for (const act of actor.acts) if (act.play) assert.ok(model(actor.who).animations.some((clip) => clip.id === act.play), `${shot.id}: ${actor.who} has no "${act.play}"`);
    if (actor.on) assert.ok(model(actor.on.who).parts.some((part) => part.id === actor.on.part), `${shot.id}: ${actor.on.who} has no "${actor.on.part}"`);
  }
});

test("each beat of the anime tour delivers a line that exists and presses buttons the pinned card has", options, () => {
  const script = ANIME_DEMO.script(), known = new Map();
  assert.deepEqual(ANIME_DEMO.tour.map((beat) => beat.line), script.map((_, index) => index), "the tour plays every line once, in order");
  let pinned = null, whole = 0;
  for (const beat of ANIME_DEMO.tour) {
    for (const parsed of cards(script[beat.line].text)) known.set(parsed.widget.id, parsed.widget);
    assert.equal(Boolean(beat.type), script[beat.line].sender === "human", `${beat.id}: only the person's lines are typed`);
    const pin = (id) => { assert.ok(known.has(id), `${beat.id} pins "${id}" before it is posted`); pinned = id; };
    if (beat.pin) pin(beat.pin);
    for (const step of beat.presses ?? []) {
      if (step.pin) pin(step.pin);
      if (step.whole) whole += 1;
      if (!step.press) continue;
      const { type, data } = known.get(pinned);
      const labels = type === "film"
        ? ["▶ Play", "❚❚ Pause", "Storyboard", "Sketch", "Words", "Sound", ...data.shots.map((_, index) => String(index + 1))]
        : ["Wireframe", "Cartoon", "Turn", "Rest", ...data.animations.map((clip) => clip.name), ...(data.parts.some((part) => part.face) ? FACE_MOODS.map((mood) => mood[0].toUpperCase() + mood.slice(1)) : [])];
      assert.ok(labels.includes(step.press), `${beat.id}: no "${step.press}" button on ${pinned}`);
    }
    if (beat.point) assert.equal(known.get(pinned).type, "film");
    assert.ok(beat.say.length > 20 && beat.voice > 0);
  }
  assert.equal(whole, 1, "the finished film is shown once, by itself");
});

test("the anime demo's opening and closing cards say what is scripted, what is the app's, and where to get it", options, () => {
  const opening = `${ANIME_DEMO.intro.lines.join(" ")} ${ANIME_DEMO.intro.say}`;
  assert.match(ANIME_DEMO.intro.lines.join(" "), /conversation is scripted/);
  assert.match(ANIME_DEMO.intro.lines.join(" "), /cards, the buttons and the video export are the app's own/);
  assert.match(opening, /The conversation is scripted, so it plays/);
  assert.match(ANIME_DEMO.outro.lines.join(" "), /your Consilium release page/);
  assert.doesNotMatch(ANIME_DEMO.outro.lines.join(" "), /github\.com\//i);
  const script = ANIME_DEMO.script();
  for (const [title, owner, take, done] of ANIME_DEMO.tasks) {
    assert.ok(take < done && done <= script.length, title);
    assert.equal(script[done - 1].sender, owner, `${title} is finished by the message from its owner`);
  }
});
