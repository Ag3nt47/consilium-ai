// Run with Playwright and Chromium. Only the actual form is under test. No app profile or service is used.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { createServer } from "vite";

const { chromium } = await import(process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href : "playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-custom-ai-"));
let server, browser;
try {
  server = await createServer({
    cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
    optimizeDeps: { noDiscovery: true, include: ["react", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
    plugins: [{ name: "custom-ai-fixture", enforce: "pre", transform(_, id) {
      id = id.replaceAll("\\", "/");
      if (id.endsWith("/src/LocalModelFit.tsx")) return "export const LocalModelFit = () => null;";
      if (id.endsWith("/src/api.ts")) return `
        export const api = {
          probeStrata: () => new Promise(resolve => { window.returnModels = resolve; }),
          addCustomAi: async (...fields) => { window.added.push(fields); return "fixture"; }
        };`;
      if (id.endsWith("/src/main.tsx")) return `
        import React from "react";
        import {createRoot} from "react-dom/client";
        import {CustomAiForm} from "./customai";
        window.added = [];
        createRoot(document.getElementById("root")).render(
          <CustomAiForm onError={message => { throw Error(message); }} onAdded={() => {}} />
        );`;
    }}],
  });
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage();
  const origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("**/*", route => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    errors.push("Unexpected external request");
    return route.abort();
  });
  await page.goto(origin);
  const button = name => page.getByRole("button", { name, exact: true });
  const save = button("Add AI");
  const key = page.getByPlaceholder("API key");
  const local = page.getByRole("checkbox");
  const verifyClear = async () => {
    assert.equal(await key.inputValue(), "");
    assert.ok(await save.isDisabled());
  };

  // Finish an old scan after a manual edit, address change or preset switch.
  const model = page.getByPlaceholder("model-name");
  for (const edit of ["address", "model", "preset"]) {
    await button("Strata (this computer)").click();
    await page.waitForFunction(() => typeof window.returnModels === "function");
    if (edit === "address") await page.getByLabel("API address").fill("http://127.0.0.1:9080/v1");
    if (edit === "model") await model.fill("manual");
    if (edit === "preset") await button("Mistral").click();
    const expected = await model.inputValue();
    await page.evaluate(async () => {
      window.returnModels([{ id: "stale-result" }]);
      delete window.returnModels;
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    });
    assert.equal(await model.inputValue(), expected, edit);
    assert.equal(await page.getByRole("button", {name:"stale-result"}).count(), 0);
  }
  await button("OpenRouter").click();
  await key.fill("fixture-one");
  await button("Mistral").click();
  await verifyClear();
  await key.fill("fixture-two");
  await page.getByLabel("API address").fill("https://fixture.invalid/v1");
  await verifyClear();
  await key.fill("fixture-three");
  await local.check();
  await local.uncheck();
  await verifyClear();
  await key.fill("fixture-four");
  await page.getByPlaceholder("Mistral").fill("Test Bot");
  await page.getByPlaceholder("model-name").fill("sample");
  await save.click();
  assert.deepEqual(await page.evaluate(() => window.added), [
    ["Test Bot", "https://fixture.invalid/v1", "sample", false, "fixture-four"],
  ]);
  await verifyClear();
  assert.deepEqual(errors, []);
  console.log("Passed delayed Strata scan isolation, preset, address and local-mode key clearing, same-service edits and explicit submission.");
} finally {
  await browser?.close();
  await server?.close();
  await rm(cacheDir, { recursive: true, force: true });
}
