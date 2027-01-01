// Run after npm run build with Playwright and Chromium available. Exercise the actual emitted
// worker under a same-origin CSP so a missing chunk or an eager dependency fails the check.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { readFile, readdir } from "node:fs/promises";
import { once } from "node:events";

const { chromium } = createRequire(import.meta.url)("playwright");
const root = new URL("../dist/assets/", import.meta.url);
const assets = new Set((await readdir(root)).filter(name => name.endsWith(".js")));
const worker = [...assets].find(name => name.startsWith("source-outline.worker-"));
assert.ok(worker, "Build the front end first");
const loads = new Map();
const server = createServer(async (request, response) => {
  response.setHeader("Content-Security-Policy", "default-src 'self'");
  if (request.url === "/") {
    response.setHeader("Content-Type", "text/html");
    response.end("<!doctype html><title>Local worker test</title>");
    return;
  }
  const name = request.url.slice(1);
  if (!assets.has(name)) { response.writeHead(404).end(); return; }
  const code = await readFile(new URL(name, root));
  loads.set(name, code.length);
  response.setHeader("Content-Type", "text/javascript");
  response.end(code);
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });
  const page = await browser.newPage();
  await page.goto("http://127.0.0.1:" + server.address().port);
  await page.evaluate(name => {
    const parser = new Worker("/" + name, { type: "module" });
    window.ask = data => new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(Error("Worker did not answer")), 30_000);
      parser.onerror = event => { clearTimeout(timeout); reject(Error(event.message)); };
      parser.onmessage = ({ data }) => { clearTimeout(timeout); data.error ? reject(Error(data.error)) : resolve(data); };
      parser.postMessage(data);
    });
  }, worker);
  const total = () => [...loads.values()].reduce((a, b) => a + b, 0);
  const python = await page.evaluate(() => window.ask({ file: new File(["def sample():\n    pass"], "a.py") }));
  assert.match(python.rows.join(" "), /sample/);
  const text = total();
  assert.ok(text < 250_000, "Text outlines should leave the compiler unloaded");
  const js = await page.evaluate(() => window.ask({ file: new File(["function hello() {}"], "b.js") }));
  assert.deepEqual(js.rows, ["1 function hello"]);
  const script = total();
  assert.ok(script > text && ![...loads.keys()].some(name => name.startsWith("diagnostic-libraries-")));
  const check = text => page.evaluate(text => window.ask({ drafts: [{ name: "c.ts", text }] }), text);
  const first = await check("const node: number = document.body;");
  assert.ok(first.issues.some(issue => issue.code === 2322));
  const diagnostics = total();
  assert.ok(diagnostics > script, "The declaration library must be deferred until the first check");
  assert.deepEqual((await check("const node: HTMLElement = document.body;")).issues, []);
  assert.equal(total(), diagnostics);
  console.log({ text, script, diagnostics });
} finally {
  await browser?.close();
  server.close();
}
