// Uses the browser demo's model folder results. No real folder or runner is opened.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-folder-scout-"));
const server = await createServer({
  cacheDir, optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "folder-scout-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { loadDemo } from "./demo-data";
        import "./styles.css";
        await loadDemo();
        const { LocalAiPreferences } = await import("./LocalAiPreferences");
        const { api } = await import("./api");
        const root = createRoot(document.getElementById("root"));
        const calls = [];
        const unexpected = () => calls.push("unexpected action");
        window.fixture = { api, calls };
        root.render(<LocalAiPreferences agents={[]} favorite={null} order={[]} customOrder={false} autoBackup={false}
          minFreeRamMb={768} cloudBelowPercent={0} onSave={unexpected} onScout={unexpected} onMove={unexpected}
          onAdopt={unexpected} archiveError="" onPractice={unexpected} onPracticeReport={unexpected} onClose={unexpected} />);
      `;
    },
  }],
});
let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ viewport: { width: 1100, height: 780 }, reducedMotion: "reduce" });
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const url = `http://127.0.0.1:${server.httpServer.address().port}`;
  await page.route("**/*", (route) => route.request().url().startsWith(url + "/") ? route.continue() : route.abort());
  await page.goto(url, { waitUntil: "commit" });
  await page.waitForFunction(() => window.fixture, null, { timeout: 120_000 });
  const panel = page.getByRole("region", { name: "LM Studio and llama.cpp model files" });
  const choose = panel.getByRole("button", { name: "Show sample folder" });
  const list = panel.getByRole("list", { name: "GGUF memory estimates" });
  await choose.waitFor();
  assert.equal(await list.count(), 0);
  await choose.click();
  await list.waitFor();
  assert.equal(await list.getByRole("listitem").count(), 2);
  assert.match(await list.innerText(), /Sample-Chat-Q4/);
  assert.match(await list.innerText(), /Fits well/);
  assert.match(await list.innerText(), /2 shards/);
  assert.match(await list.innerText(), /Too big/);
  assert.match(await panel.innerText(), /Incomplete or conflicting/);
  assert.equal(await list.locator("button, a").count(), 0);
  await panel.getByRole("button", { name: "Clear folder results" }).click();
  assert.equal(await list.count(), 0);
  await page.setViewportSize({ width: 390, height: 740 });
  await page.evaluate(() => {
    fixture.api.scoutModelFolder = async () => ({
      budget_mb: null, incomplete_sets: 0, skipped: 2, limited: true,
      models: [{ name: "a".repeat(175), files: 1, size_mb: 64, needs_mb: 1097, fit: null }],
    });
  });
  await choose.click();
  await list.waitFor();
  assert.match(await panel.innerText(), /Partial scan/);
  assert.match(await panel.innerText(), /Fit unknown/);
  assert.ok(await list.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
  await page.evaluate(() => { fixture.api.scoutModelFolder = async () => null; });
  await choose.click();
  await panel.getByText("No folder selected.").waitFor();
  assert.equal(await list.count(), 0);
  await page.evaluate(() => {
    fixture.api.scoutModelFolder = async () => { throw Error("/private/fixture/model.gguf"); };
  });
  await choose.click();
  await panel.getByText(/Could not scan/).waitFor();
  assert.doesNotMatch(await panel.innerText(), /private/);
  assert.deepEqual(await page.evaluate(() => fixture.calls), []);
  assert.deepEqual(errors, []);
  console.log("Passed folder estimates, unknown RAM, partial results, cancellation, private errors, clear and narrow layout.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
