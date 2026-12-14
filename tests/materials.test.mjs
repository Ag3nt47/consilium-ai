import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import {
  MAX_MATERIAL_BYTES,
  isMaterialLanguage,
  materialDownload,
  materialPreviewDocument,
  parseMaterial,
} from "../src/materials.mjs";

const material = (overrides = {}) => JSON.stringify({
  version: 1,
  title: "Quarterly overview",
  format: "html",
  content: "<section><h1>42%</h1><p>Complete</p></section>",
  height: 480,
  ...overrides,
});

test("material and strata fences share the native material protocol", () => {
  assert.equal(isMaterialLanguage("material"), true);
  assert.equal(isMaterialLanguage("STRATA"), true);
  assert.equal(isMaterialLanguage("html"), false);
});

test("valid materials get bounded display and export metadata", () => {
  const parsed = parseMaterial(material({ filename: "../Quarterly Report.HTML" }));
  assert.equal(parsed.ok, true);
  assert.deepEqual(
    { title: parsed.material.title, format: parsed.material.format, height: parsed.material.height, filename: parsed.material.filename },
    { title: "Quarterly overview", format: "html", height: 480, filename: "Quarterly-Report.html" },
  );
  const preview = materialPreviewDocument(parsed.material);
  assert.match(preview, /Content-Security-Policy/);
  assert.match(preview, /script-src 'none'/);
  assert.match(preview, /connect-src 'none'/);
  assert.match(preview, /<section><h1>42%/);
  const exported = materialDownload(parsed.material);
  assert.equal(exported.filename, "Quarterly-Report.html");
  assert.match(exported.mime, /^text\/html/);
  assert.equal(exported.content, preview);
});

test("SVG, Markdown, JSON, text and website links remain passive and export in their native formats", () => {
  const svg = parseMaterial(material({ format: "svg", content: '<svg xmlns="http://www.w3.org/2000/svg"><rect width="20" height="10"/></svg>' }));
  assert.equal(svg.ok, true);
  assert.equal(materialDownload(svg.material).mime, "image/svg+xml;charset=utf-8");

  const markdown = parseMaterial(material({
    format: "markdown",
    content: "# Safe <script>alert(1)</script>\n\n- **one**\n- two\n\n| Name | Value |\n| --- | ---: |\n| CPU | `42%` |\n\n> Quoted\n\n```js\nconst safe = true;\n```",
  }));
  assert.equal(markdown.ok, true);
  const markdownPreview = materialPreviewDocument(markdown.material);
  assert.match(markdownPreview, /<h1>Safe &lt;script&gt;alert\(1\)&lt;\/script&gt;<\/h1>/);
  assert.match(markdownPreview, /<ul><li><strong>one<\/strong><\/li><li>two<\/li><\/ul>/);
  assert.match(markdownPreview, /<table><thead><tr><th>Name<\/th><th>Value<\/th>/);
  assert.match(markdownPreview, /<blockquote>Quoted<\/blockquote>/);
  assert.match(markdownPreview, /<pre class="markdown-code"><code data-language="js">const safe = true;/);
  assert.doesNotMatch(markdownPreview, /<script>alert/);

  const json = parseMaterial(material({ format: "json", content: { labels: ["A"], values: [4] } }));
  assert.equal(json.ok, true);
  assert.equal(json.material.content, '{\n  "labels": [\n    "A"\n  ],\n  "values": [\n    4\n  ]\n}');

  const text = parseMaterial(material({ format: "text", content: "<b>shown literally</b>" }));
  assert.equal(text.ok, true);
  assert.match(materialPreviewDocument(text.material), /&lt;b&gt;shown literally&lt;\/b&gt;/);

  const link = parseMaterial(material({ format: "link", content: "https://example.com/demo?q=1" }));
  assert.equal(link.ok, true);
  assert.equal(link.material.content, "https://example.com/demo?q=1");
  assert.match(materialPreviewDocument(link.material), /https:\/\/example\.com\/demo\?q=1/);
  assert.equal(materialDownload(link.material).mime, "text/plain;charset=utf-8");
  for (const content of [
    "http://example.com",
    "javascript:alert(1)",
    "https://user:pass@example.com/",
    "https://localhost/admin",
    "https://127.0.0.1/admin",
    "https://[::1]/admin",
    "https://router.local/admin",
  ]) {
    const rejected = parseMaterial(material({ format: "link", content }));
    assert.equal(rejected.ok, false);
    assert.match(rejected.error, /public HTTPS URL/);
  }
});

test("active code, navigation, network loads and malformed SVG are rejected", () => {
  for (const content of [
    "<script>alert(1)</script>",
    '<img src="https://tracker.example/pixel">',
    '<a href="javascript:alert(1)">go</a>',
    '<a href="jav&#x61;script:alert(1)">go</a>',
    '<button onclick="alert(1)">go</button>',
    '<style>@import "https://tracker.example/a.css"</style>',
    '<iframe src="data:text/html,hi"></iframe>',
    '<img srcset="https://tracker.example/one.png 1x, https://tracker.example/two.png 2x">',
    '<video poster="https://tracker.example/poster.png"></video>',
    '<img src="data:image/svg+xml;base64,PHN2Zy8+">',
    '<div style="background:url(data:image/svg+xml;base64,PHN2Zy8+)"></div>',
  ]) {
    const parsed = parseMaterial(material({ content }));
    assert.equal(parsed.ok, false, content);
    assert.match(parsed.error, /Unsafe material/);
  }
  assert.equal(parseMaterial(material({ format: "svg", content: "<rect/>" })).ok, false);
  for (const content of [
    '<svg xmlns="http://www.w3.org/2000/svg"><animate attributeName="href" values="https://example.test"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg" xml:base="https://example.test"><image href="#asset"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><style>rect{fill:url(https://example.test/a)}</style></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><rect filter="url(&#x68;ttps://tracker.example/filter.svg#blur)"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><rect fill="url(h\\ttps://example.test/paint.svg#x)"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><rect fill="u\\72 l(https://example.test/paint.svg#x)"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><image href="https://example.test/image.png\n"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg" xmlns:s="http://www.w3.org/2000/svg"><s:script>alert(1)</s:script></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg" xmlns:x="http://www.w3.org/2000/svg"><x:foreignObject><p>nested document</p></x:foreignObject></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><text>&#0;</text></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><text>bad\u0001character</text></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><use xlink:href="#asset"/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg" xmlns:a="urn:same" xmlns:b="urn:same"><use a:href="#a" b:href="#b"/></svg>',
    '<svg><rect/></svg>',
    '<svg xmlns="https://example.test/not-svg"><rect/></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"></svg><svg xmlns="http://www.w3.org/2000/svg"></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><g></svg>',
    '<svg xmlns="http://www.w3.org/2000/svg"><rect width=20/></svg>',
  ]) {
    assert.equal(parseMaterial(material({ format: "svg", content })).ok, false, content);
  }
  const localPaint = parseMaterial(material({
    format: "svg",
    content: '<svg xmlns="http://www.w3.org/2000/svg"><defs><linearGradient id="paint"/></defs><rect fill="url(#paint)"/></svg>',
  }));
  assert.equal(localPaint.ok, true);
  const localXlink = parseMaterial(material({
    format: "svg",
    content: '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><use id="asset" xlink:href="#asset"/></svg>',
  }));
  assert.equal(localXlink.ok, true);
});

test("invalid envelopes and oversized content fail without partial rendering", () => {
  for (const source of [
    "",
    "[]",
    "not json",
    material({ version: 2 }),
    material({ title: "" }),
    material({ format: "canvas" }),
    material({ height: 179 }),
    material({ content: "" }),
  ]) {
    assert.equal(parseMaterial(source).ok, false, source.slice(0, 50));
  }
  const oversized = material({ format: "text", content: "x".repeat(MAX_MATERIAL_BYTES + 1) });
  assert.equal(parseMaterial(oversized).ok, false);

  // Compact, deeply nested JSON can be tiny on input but grow quadratically
  // when canonical indentation is added. Bound the bytes that preview/export
  // actually consume, not only the wire representation.
  let nested = 0;
  for (let depth = 0; depth < 400; depth += 1) nested = [nested];
  const expandedSources = [JSON.stringify(nested), nested]
    .map((content) => material({ format: "json", content }));
  const stringify = JSON.stringify;
  let prettyPrintAttempted = false;
  JSON.stringify = (...arguments_) => {
    if (arguments_[2] === 2) {
      prettyPrintAttempted = true;
      throw new Error("oversized JSON reached pretty printing");
    }
    return stringify(...arguments_);
  };
  try {
    for (const source of expandedSources) {
      const expandedJson = parseMaterial(source);
      assert.equal(expandedJson.ok, false);
      assert.match(expandedJson.error, /Normalized JSON material content exceeds/);
    }
  } finally {
    JSON.stringify = stringify;
  }
  assert.equal(prettyPrintAttempted, false);
});

test("chat integration keeps preview explicit, sandboxed, persistent and exportable", async () => {
  const read = (path) => readFile(new URL(`../${path}`, import.meta.url), "utf8");
  const [card, app, api, backend, prompt, capabilitySource, tauriConfigSource] = await Promise.all([
    read("src/MaterialCard.tsx"),
    read("src/App.tsx"),
    read("src/api.ts"),
    read("src-tauri/src/lib.rs"),
    read("src-tauri/src/prompt.rs"),
    read("src-tauri/capabilities/default.json"),
    read("src-tauri/tauri.conf.json"),
  ]);
  const capability = JSON.parse(capabilitySource);
  const tauriConfig = JSON.parse(tauriConfigSource);
  assert.match(card, /useState\(false\)/);
  assert.match(card, /sandbox=""/);
  assert.match(card, /referrerPolicy="no-referrer"/);
  assert.match(card, /Open window/);
  assert.match(card, /Load live/);
  assert.match(card, /Unload live/);
  assert.match(card, /src=\{material\.content\}/);
  assert.match(card, /LIVE_FRAME_SANDBOX/);
  assert.match(card, /allow-scripts/);
  assert.match(card, /referrerPolicy="no-referrer"/);
  assert.match(card, /createPortal/);
  assert.match(card, /api\.openExternalUrl\(material\.content\)/);
  assert.match(card, /api\.saveMaterial\(path, download\.content\)/);
  assert.match(app, /isMaterialLanguage\(fence\.lang\)/);
  assert.match(api, /invoke<void>\("save_material"/);
  assert.match(backend, /materials::save_material/);
  assert.match(backend, /open_external_url/);
  assert.match(prompt, /one closed `material` fence/);
  assert.match(prompt, /SVG for pictures, diagrams, and offline maps/);
  assert.match(prompt, /external website or live map/);
  assert.match(prompt, /explicitly clicks Load live/);
  assert.ok(capability.permissions.includes("dialog:allow-save"));
  assert.match(tauriConfig.app.security.csp, /frame-src 'self' https:/);
});

test("generated and attached pictures and documents render inside chat with bounded previews", async () => {
  const read = (path) => readFile(new URL(`../${path}`, import.meta.url), "utf8");
  const [attachments, app, api, backend, attachBackend] = await Promise.all([
    read("src/ChatAttachments.tsx"),
    read("src/App.tsx"),
    read("src/api.ts"),
    read("src-tauri/src/lib.rs"),
    read("src-tauri/src/attach.rs"),
  ]);
  assert.match(attachments, /IntersectionObserver/);
  assert.match(attachments, /<img src=\{preview\.content\}/);
  assert.match(attachments, /chat-document-preview/);
  assert.match(app, /<ChatAttachments conversation=\{current\}/);
  assert.match(api, /invoke<AttachmentPreview>\("preview_attachment"/);
  assert.match(backend, /preview_attachment/);
  assert.match(attachBackend, /MAX_PREVIEW_IMAGE_BYTES/);
  assert.match(attachBackend, /that isn't one of this conversation's attachments/);
});
