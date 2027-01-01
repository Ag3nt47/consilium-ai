import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { strToU8, zipSync } from "fflate";
import { wordParagraphs } from "../src/features/library/docx.mjs";

const main = "word/document.xml";
const zip = (xml, level = 6) => zipSync({ [main]: strToU8(xml) }, { level });

test("Word search refuses missing, truncated, encrypted and oversized archives", async () => {
  await assert.rejects(wordParagraphs(zipSync({ "docProps/core.xml": strToU8("metadata") })), /invalid/i);
  const binary = zip("<a/>");
  await assert.rejects(wordParagraphs(binary.subarray(0, -1)), /invalid/i);
  binary[6] |= 1;
  await assert.rejects(wordParagraphs(binary), /invalid/i);
  await assert.rejects(wordParagraphs(new Uint8Array(10 * 1024 * 1024 + 1)), /10 MiB/);
});

test("DOCX checks both advertised and actual inflation sizes and CRC before parsing", async () => {
  const archive = zip("x".repeat(16_000));
  const view = new DataView(archive.buffer, archive.byteOffset, archive.length);
  const central = view.getUint32(archive.length - 6, true);
  for (const size of [4 * 1024 * 1024 + 1, 16]) {
    view.setUint32(22, size, true);
    view.setUint32(central + 24, size, true);
    await assert.rejects(wordParagraphs(archive), size === 16 ? /declared size/ : /4 MiB/);
  }
  const corrupt = zip("<word/>", 0);
  corrupt[30 + main.length] ^= 1;
  await assert.rejects(wordParagraphs(corrupt), /damaged/i);
});

test("DOCX rejects DTDs, external entities and XML stylesheets before DOM parsing", async () => {
  for (const xml of [
    '<!DOCTYPE a SYSTEM "https://example.invalid/dtd"><a/>',
    '<!ENTITY b SYSTEM "file:///private"><a/>',
    '<?xml-stylesheet href="https://example.invalid/style"?><a/>',
  ]) await assert.rejects(wordParagraphs(zip(xml)), /declarations/);
});

// Optional real WebView-equivalent DOM check. Use DOCX_BROWSER=1 for Playwright's
// bundled Chromium, or set DOCX_BROWSER to a Chromium executable.
test("Word body text includes table cells and excludes hidden, deleted and embedded content", {
  skip: !process.env.DOCX_BROWSER,
}, async () => {
  const { chromium } = createRequire(import.meta.url)("playwright");
  const executablePath = process.env.DOCX_BROWSER === "1" ? undefined : process.env.DOCX_BROWSER;
  const browser = await chromium.launch({ executablePath });
  try {
    const page = await browser.newPage();
    const source = await readFile(new URL("../src/features/library/docx.mjs", import.meta.url), "utf8");
    const fflate = await readFile(new URL("../node_modules/fflate/esm/browser.js", import.meta.url), "utf8");
    const unexpected = [];
    await page.route("**/*", (route) => {
      const url = route.request().url();
      if (url === "http://docx.test/") return route.fulfill({ contentType: "text/html", body:
        '<script type="importmap">{"imports":{"fflate":"/fflate.js"}}</script>' });
      if (url === "http://docx.test/docx.js" || url === "http://docx.test/fflate.js") {
        return route.fulfill({ contentType: "application/javascript", body: url.endsWith("docx.js") ? source : fflate });
      }
      unexpected.push(url);
      return route.abort();
    });
    await page.goto("http://docx.test/");
    const results = await page.evaluate(async () => {
      const { wordParagraphs } = await import("/docx.js");
      const { zipSync, strToU8 } = await import("/fflate.js");
      const ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
      const run = (text) => `<w:r><w:t>${text}</w:t></w:r>`;
      const para = (text) => `<w:p>${run(text)}</w:p>`;
      const doc = (body) => `<?xml version="1.0"?><w:document xmlns:w="${ns}"><w:body>${body}</w:body></w:document>`;
      const archive = (text) => zipSync({
        "word/document.xml": strToU8(text),
        "word/styles.xml": strToU8(`<w:styles xmlns:w="${ns}">
          <w:style w:styleId="secret"><w:rPr><w:vanish/></w:rPr></w:style>
          <w:style w:styleId="derived"><w:basedOn w:val="secret"/></w:style></w:styles>`),
        "word/header1.xml": strToU8(doc(para("private header"))),
        "word/embeddings/file.xml": strToU8(doc(para("private file"))),
        "docProps/core.xml": strToU8(doc(para("private metadata"))),
      });
      const sample = doc(`<w:p>${run("Before &amp; ")}<w:hyperlink>${run("after")}</w:hyperlink>
        <w:del>${run("private")}</w:del><w:moveFrom>${run("old")}</w:moveFrom>
        <w:r><w:rPr><w:vanish/></w:rPr><w:t>hidden</w:t></w:r>
        <w:r><w:rPr><w:rStyle w:val="derived"/></w:rPr><w:t>hidden by style</w:t></w:r>
        <w:r><w:instrText>field</w:instrText><w:object>${para("object")}</w:object></w:r></w:p>
        <w:tbl><w:tr><w:tc>${para("Cell A")}</w:tc><w:tc>${para("Cell B")}</w:tc>
        <w:tc><w:tcPr><w:cellDel/></w:tcPr>${para("deleted cell")}</w:tc></w:tr>
        <w:tr><w:trPr><w:del/></w:trPr><w:tc>${para("deleted row")}</w:tc></w:tr></w:tbl>
        <w:p><w:ins>${run("new")}</w:ins><w:r><w:tab/><w:t>words</w:t><w:br/><w:t>line</w:t></w:r></w:p>`);
      const good = await wordParagraphs(archive(sample));
      const rejected = [];
      for (const text of [doc("<w:p>"), "<fake/>", doc(para("x".repeat(1_000_001))),
        doc("<w:tbl>".repeat(130) + "</w:tbl>".repeat(130))]) {
        try { await wordParagraphs(archive(text)); rejected.push(false); } catch { rejected.push(true); }
      }
      return { good, rejected };
    });
    assert.deepEqual(results.good, ["Before & after", "Cell A", "Cell B", "new\twords\nline"]);
    assert.deepEqual(results.rejected, [true, true, true, true]);
    assert.deepEqual(unexpected, []);
  } finally {
    await browser.close();
  }
});
