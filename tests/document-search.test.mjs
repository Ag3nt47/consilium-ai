import { test } from "node:test";
import assert from "node:assert/strict";
import { checkDocuments, passages, findDocuments, documentQuote, documentCitation } from "../src/features/library/document-search.mjs";

test("temporary document selection bounds size, types, count and duplicate citations", () => {
  const file = (name, size = 1) => ({ name, size });
  const mib = 1024 * 1024;
  checkDocuments([file("notes.DOCX"), file("report.pdf")]);
  for (const bad of [[],[file("empty.pdf", 0)], [file("module.docm")], [file("report.pdf"),file("REPORT.PDF")],
    [file("large.pdf", 10*mib+1)], Array.from({length: 3}, (_,i) => file(i+".pdf", 9*mib)),
    Array.from({length: 9}, (_,i) => file(i+".pdf"))]) assert.throws(() => checkDocuments(bad));
});

test("pages stay numbered across blank pages and exact phrases rank before scattered terms", () => {
  const rows = [...passages("manual.pdf", ["", "Cable and router"]), ...passages("plan.docx", ["notes", "Try cable router together"])];
  const hits = findDocuments(rows, "CABLE   router");
  assert.deepEqual(hits.map(documentCitation), ["plan.docx, paragraph 2", "manual.pdf, page 2"]);
  assert.deepEqual(findDocuments(rows, "missing notes"), []);
  assert.deepEqual(findDocuments(rows, "  "), []);
  assert.throws(() => passages("scan.pdf", ["", "   "]), /OCR/);
});

test("passage boundaries preserve phrases and the quote encloses document fences", () => {
  const rows = passages("plan\n.docx", ["a".repeat(1196) + "blue skies ``` end"]);
  const [hit] = findDocuments(rows, "blue skies");
  assert.equal(hit.offset, 1080);
  assert.match(documentQuote(hit), /^From plan .docx, paragraph 1 \(continued\)\n````text\n.*``` end\n````\n$/);
  assert.throws(() => passages("book.pdf", ["a".repeat(1_000_001)]), /million/);
});
