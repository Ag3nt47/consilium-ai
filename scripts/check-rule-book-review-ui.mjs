// Uses the browser demo's in-memory rule books. No native settings are opened.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-rules-"));
const server = await createServer({
  cacheDir, optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "rule-book-review-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { loadDemo } from "./demo-data";
        import "./styles.css";
        await loadDemo();
        const { RuleBooks } = await import("./RuleBooks");
        const { api } = await import("./api");
        const root = createRoot(document.getElementById("root"));
        window.fixture = { api, show: () => root.render(<RuleBooks conversation={null} onClose={() => root.render(null)} />) };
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
  const button = name => page.getByRole("button", { name, exact: true });
  const compare = button("Compare with shipped version");
  const restore = button("Restore shipped version");
  const editor = page.getByRole("textbox", { name: "Text of core" });
  const read = () => page.evaluate(async () => (await fixture.api.readRuleBook("core"))[0]);
  const save = text => page.evaluate(text => fixture.api.saveRuleBook("core", text), text);
  const show = async () => {
    await page.evaluate(() => window.fixture.show());
    await editor.waitFor();
  };
  const original = await read();
  await show();
  assert.equal(await compare.count(), 0);
  const draft = original + "\n<script>untrusted draft</script>";
  await editor.fill(draft);
  await compare.click();
  assert.equal(await restore.count(), 0);
  assert.match(await page.locator(".sbs-gone").first().innerText(), /<script>untrusted draft<\/script>/);
  assert.equal(await page.locator(".sbs script").count(), 0);
  await page.keyboard.press("Escape");
  assert.equal(await editor.inputValue(), draft);
  assert.equal(await read(), original);
  await button("Save").click();
  await page.getByText("Saved core.", { exact: true }).waitFor();
  const saved = await read();
  await editor.fill("Unsaved second draft");
  await compare.click();
  assert.equal(await restore.count(), 0);
  await button("Compare saved text").click();
  await restore.waitFor();
  assert.match(await page.locator(".rule-books-pending").innerText(), /discards your unsaved draft/);
  const changed = await page.locator(".sbs tbody tr").count();
  await page.getByLabel("Only show changes").uncheck();
  assert.ok(await page.locator(".sbs tbody tr").count() > changed);
  assert.equal(await read(), saved);
  await save("Newer edit");
  await restore.click();
  await page.getByRole("alert").waitFor();
  assert.match(await page.getByRole("alert").innerText(), /changed after it was opened/);
  assert.equal(await read(), "Newer edit\n");
  await button("Back to editor").click();
  assert.equal(await editor.inputValue(), "Unsaved second draft");
  await button("Done").click();
  await button("Discard").click();
  await editor.waitFor({ state: "detached" });

  await save(Array.from({ length: 260 }, (_, i) => "Local rule " + i).join("\n"));
  await page.setViewportSize({ width: 390, height: 740 });
  await show();
  await compare.click();
  assert.equal(await page.locator(".sbs tbody tr").count(), 200);
  await button("Next rows").click();
  await page.getByText(/Local rule 259/).waitFor();
  assert.ok(await page.getByRole("dialog").evaluate(d => d.scrollWidth <= d.clientWidth + 1));
  await button("Previous rows").click();
  await restore.click();
  await editor.waitFor();
  assert.equal(await editor.inputValue(), original);
  assert.equal(await read(), original);
  assert.equal(await compare.count(), 0);
  await button("New rule book").click();
  await page.getByRole("textbox", { name: "Name of the new rule book" }).fill("team-rules");
  await button("Create").click();
  await button("Save").click();
  await page.getByText("Saved team-rules.", { exact: true }).waitFor();
  assert.equal(await compare.count(), 0);
  assert.equal(await restore.count(), 0);
  assert.deepEqual(errors, []);
  console.log("Passed rule book review, cancellation, conflict, narrow layout, pagination and restore.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
