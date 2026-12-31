import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { parseWidget } from "../src/genui.mjs";
import { cardsBeingWritten, closings, grownCard } from "../src/features/more-cards/growing.mjs";

const card = (type, data) => JSON.stringify({ widget_id: "c", type, version: 2, title: "Load “by” hour", lifecycle_state: "ready", source_run_id: "r", data });
const table = card("table", { columns: ["Hour", "Runs"], rows: [["09", 3], ["10", 7], ["11 \\ é 😀", 2]], caption: "Made \"up\"" });

test("a card grows as it is written and never goes back", () => {
  let rows = -1, seen = 0;
  for (let length = 0; length <= table.length; length += 1) {
    const grown = grownCard(table.slice(0, length));
    if (!grown) { assert.equal(seen, 0, `nothing at ${length} after something was there`); continue; }
    const { widget } = parseWidget(grown);
    assert.equal(widget.state, "partial");
    assert.ok(widget.data.rows.length >= rows, `${widget.data.rows.length} rows at ${length}, ${rows} before`);
    rows = widget.data.rows.length;
    seen += 1;
  }
  assert.equal(rows, 3);
  assert.ok(seen > 40, "it is seen well before it is finished");
});

test("what is not a card yet, or is drawn only when finished, is not drawn", () => {
  for (const text of ["", "[", "{", '{"widget_id":"c","type":"ta', "}{", '{"a":]', "not json", card("model", { parts: [] }).slice(0, -3)]) assert.equal(grownCard(text), null, text);
  assert.deepEqual(closings("}"), []);
});

test("a long card is closed quickly", () => {
  const long = card("table", { columns: ["a"], rows: Array.from({ length: 6000 }, (_, at) => [`row ${at}`]) }).slice(0, -5);
  const start = performance.now();
  grownCard(long);
  assert.ok(performance.now() - start < 1500);
});

test("the cards of a draft are found in order, finished or not", () => {
  const tick = "```";
  assert.deepEqual(cardsBeingWritten(`One\n${tick}widget\n{"a":1}\n${tick}\n${tick}js\nx\n${tick}\n${tick}widget\n{"b"`), ['{"a":1}', '{"b"']);
});

test("a card that is still being written cannot be pressed", () => {
  const code = readFileSync(new URL("../src/WidgetCard.tsx", import.meta.url), "utf8");
  assert.match(code, /return <div className="genui-growing" inert><WidgetCard source=\{source\}/);
});
