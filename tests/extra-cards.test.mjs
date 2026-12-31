// The kinds of card that features bring (src/cards). Each is tried here with its own example, so a
// new one needs no test of its own to be held to the rules of the nineteen.
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import test from "node:test";
import { EXTRA_KINDS, extraWidgetTypes } from "../src/cards/index.mjs";
import { CORE_WIDGET_TYPES, WIDGET_TYPES, parseWidget, widgetText } from "../src/genui.mjs";

const here = (path) => new URL(`../src/cards/${path}`, import.meta.url);
const fence = (type, data) => JSON.stringify({ widget_id: `a-${type}`, type, version: 1, title: "A card", lifecycle_state: "ready", source_run_id: "test", data });
const kind = (type) => ({
  type, guidance: "A dial.", example: { value: 3 }, refused: {},
  make: ({ number, bad }) => ({ label: "Dial", actions: {}, check: (data) => (number(data.value) === null ? bad("A dial needs a value.") : { ok: true, data: { value: data.value } }), text: (data) => [String(data.value)] }),
});

test("a feature's kind gets the readers of genui.mjs and may not take a name that is taken", () => {
  const kit = { number: (value) => (typeof value === "number" ? value : null), bad: (error) => ({ ok: false, error }) };
  const types = extraWidgetTypes(kit, CORE_WIDGET_TYPES, [kind("dial")]);
  assert.deepEqual(Object.keys(types), ["dial"]);
  assert.deepEqual(types.dial.check({ value: 3 }), { ok: true, data: { value: 3 } });
  assert.equal(types.dial.check({}).ok, false);
  assert.throws(() => extraWidgetTypes(kit, CORE_WIDGET_TYPES, [kind("chart")]), /Two kinds of card are called chart/);
  assert.throws(() => extraWidgetTypes(kit, {}, [kind("dial"), kind("dial")]), /Two kinds of card are called dial/);
});

test("the nineteen stay as they were, with the features' kinds after them", () => {
  assert.deepEqual(Object.keys(WIDGET_TYPES), [...Object.keys(CORE_WIDGET_TYPES), ...EXTRA_KINDS.map((one) => one.type)]);
  assert.deepEqual(EXTRA_KINDS.map((one) => one.type), EXTRA_KINDS.map((one) => one.type).sort(), "in the order of the alphabet, so two features rarely edit the same line");
});

test("each kind passes its example, refuses its bad one, and has a body, guidance and words", () => {
  const types = readFileSync(here("index.d.mts"), "utf8");
  for (const one of EXTRA_KINDS) {
    const good = parseWidget(fence(one.type, one.example));
    assert.equal(good.ok, true, `${one.type}: ${good.error}`);
    assert.ok(widgetText(good.widget).join("").trim(), `${one.type} can say itself in plain words`);
    const refused = parseWidget(fence(one.type, one.refused));
    assert.equal(refused.ok, false, `${one.type} refuses its bad example`);
    assert.notEqual(refused.error, "The widget's data could not be read.", `${one.type} says what is wrong and does not break`);
    for (const data of [{}, { items: 3 }, { value: "x".repeat(9000) }]) assert.doesNotThrow(() => parseWidget(fence(one.type, data)));
    assert.ok(one.guidance.trim().length > 40 && one.guidance.includes(`"${one.type}"`), `${one.type} is explained to the AIs`);
    assert.ok(existsSync(here(`${one.type}.card.tsx`)), `${one.type} has a body`);
    assert.match(types, new RegExp(`\\n  "?${one.type}"?: `), `${one.type} is named in index.d.mts`);
  }
});

test("a body in the folder belongs to a kind, and is drawn by the one line for all of them", () => {
  const kinds = new Set(EXTRA_KINDS.map((one) => one.type));
  for (const file of readdirSync(here("."))) if (file.endsWith(".card.tsx")) assert.ok(kinds.has(file.slice(0, -".card.tsx".length)), file);
  const card = readFileSync(new URL("../src/WidgetCard.tsx", import.meta.url), "utf8");
  assert.match(card, /import\.meta\.glob<[^>]*>*\(?[^)]*"\.\/cards\/\*\.card\.tsx"\)/);
  assert.equal(card.split("<ExtraBody ").length, 2);
});
