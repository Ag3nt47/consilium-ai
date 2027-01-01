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

test("only the latest fourteen cuts survive, including repeated endings and quoted punctuation", () => {
  const items = Array.from({ length: 60 }, (_, i) => String(i));
  const prefix = '{"values":[';
  const source = prefix + items.join(",") + ',"x[,}]\\u0';
  assert.deepEqual(closings(source), [
    prefix + items.join(",") + ',"x[,}]"]}',
    ...Array.from({ length: 14 }, (_, i) => prefix + items.slice(0, items.length - i).join(",") + "]}"),
  ]);
  assert.deepEqual(closings('{"a":[{},['), [
    '{"a":[{},[]]}', '{"a":[{},[]]}', '{"a":[{}]}', '{"a":[{}]}', '{"a":[{}]}', '{"a":[]}', '{}',
  ]);
});

test("a deeply nested draft closes without recursion and mismatched delimiters still reject every cut", () => {
  const start = '{"data":' + "[".repeat(20_000);
  const result = closings(start);
  assert.equal(result.length, 15);
  assert.equal(result[0], start + "]".repeat(20_000) + "}");
  assert.deepEqual(closings(start + "}"), []);
  assert.equal(grownCard('{"type":"table","data":' + "[".repeat(20_000)), null);
});

test("a table can still fall back to its last permitted row but cannot bypass the row limit", () => {
  const rows = Array.from({ length: 320 }, (_, i) => [i]);
  const partial = count => card("table", { columns: ["n"], rows: rows.slice(0, count) });
  assert.equal(parseWidget(grownCard(partial(300))).widget.data.rows.length, 300);
  assert.equal(parseWidget(grownCard(partial(301))).widget.data.rows.length, 300);
  assert.equal(grownCard(partial(320)), null);
});

test("the cards of a draft are found in order, finished or not", () => {
  const tick = "```";
  assert.deepEqual(cardsBeingWritten(`One\n${tick}widget\n{"a":1}\n${tick}\n${tick}js\nx\n${tick}\n${tick}widget\n{"b"`), ['{"a":1}', '{"b"']);
});

test("a card that is still being written cannot be pressed", () => {
  const code = readFileSync(new URL("../src/WidgetCard.tsx", import.meta.url), "utf8");
  assert.match(code, /return <div className="genui-growing" inert><WidgetCard source=\{source\}/);
});
