// Build only the Source outline panel and its worker. No project files or installed app are used.
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import react from "@vitejs/plugin-react";
import { build, preview } from "vite";

const { chromium } = await import(process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href : "playwright");
const temp = await mkdtemp(join(tmpdir(), "consilium-outline-"));
let server, browser;
try {
  const config = {
    configFile: false, publicDir: false, logLevel: "error", worker: { format: "es" },
    build: { outDir: join(temp, "dist"), minify: false },
  };
  await build({
    ...config,
    plugins: [react(), { name: "outline-download-fixture", enforce: "pre", transform(_, id) {
      if (id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import SourceOutline from "./SourceOutline";
        window.copies = [];
        createRoot(document.getElementById("root")).render(
          <SourceOutline copyText={async text => { window.copies.push(text); }} />
        );`;
    }}],
  });
  server = await preview({ ...config, preview: { host: "127.0.0.1", port: 0, strictPort: false } });
  browser = await chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM || undefined });
  const page = await browser.newPage({ acceptDownloads: true });
  const downloads = [], errors = [];
  page.on("download", item => downloads.push(item));
  page.on("pageerror", error => errors.push(error.message));
  const origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  await page.route("**/*", route => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    errors.push("External request");
    return route.abort();
  });
  await page.goto(origin);
  const source = join(temp, "sample.ts");
  const original = "\uFEFF// 🌊\r\nexport function greet() { return 1; }\r\n// Keep this\r\n";
  await writeFile(source, original);
  const button = name => page.getByRole("button", { name, exact: true });
  const download = button("Download edited copy");
  await page.getByText("Source outline", { exact: true }).click();
  await page.getByLabel("Source file").setInputFiles(source);
  await button("Build outline").click();
  await page.getByText("Preview one declaration replacement").click();
  await page.getByLabel("Declaration name").fill("greet");
  await button("Read declaration").click();
  const editor = page.getByRole("textbox", { name: /Replacement/ });
  const fresh = (await editor.inputValue()).replace("return 1", "return 2");
  await editor.fill(fresh);
  assert.equal(await download.count(), 0);
  await button("Preview replacement").click();
  const [item] = await Promise.all([page.waitForEvent("download"), download.click()]);
  assert.equal(item.suggestedFilename(), "edited-sample.ts.txt");
  const expected = original.replace("return 1", "return 2");
  assert.deepEqual(await readFile(await item.path()), Buffer.from(expected));
  assert.deepEqual(await readFile(source), Buffer.from(original));
  assert.deepEqual(await page.evaluate(() => window.copies), []);
  await page.getByText(/Download requested for edited-sample/).waitFor();
  await page.evaluate(() => {
    const create = URL.createObjectURL;
    URL.createObjectURL = () => {
      URL.createObjectURL = create;
      throw Error("Unavailable");
    };
  });
  await download.click();
  await page.getByRole("alert").filter({ hasText: /Could not start the download/ }).waitFor();
  assert.deepEqual(await page.evaluate(() => window.copies), []);
  await button("Copy edited file").click();
  await page.getByText(/Edited file copied/).waitFor();
  assert.deepEqual(await page.evaluate(() => window.copies), [expected]);

  await editor.fill(fresh.replace("return 2", "return 3"));
  assert.equal(await download.count(), 0);
  await button("Preview replacement").click();
  await download.waitFor();
  await writeFile(source, original + "// Changed outside the selected function\r\n");
  await download.click();
  await page.getByRole("alert").filter({ hasText: /changed or became unreadable/ }).waitFor();
  assert.equal(await download.count(), 0);
  assert.equal(downloads.length, 1);
  assert.deepEqual(errors, []);
  console.log("Verified a separate byte-exact UTF-8 download, untouched original, independent clipboard and stale preview refusal.");
} finally {
  await browser?.close();
  await server?.close();
  await rm(temp, { recursive: true, force: true });
}
