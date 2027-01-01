// Run after npm run build. Use only the browser demo and bundled chunks, without saving Settings.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { preview } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const server = await preview({ preview: { host: "127.0.0.1", port: 0, strictPort: false } });
const base = "http://127.0.0.1:" + server.httpServer.address().port;
const panels = ["MeaningSearch", "LocalAiPreferences", "ConversationSearch", "UpdateRepository", "ProcessInventoryView"];
const requested = new Set();
const errors = [];
let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });
  const page = await browser.newPage({ viewport: { width: 1440, height: 960 }, reducedMotion: "reduce" });
  page.on("pageerror", error => errors.push(error.message));
  page.on("response", response => {
    const name = response.url().split("/").pop();
    if (!name.endsWith(".js")) return;
    if (!response.ok()) errors.push(name);
    for (const panel of panels) if (name.startsWith(panel + "-")) requested.add(panel);
  });
  await page.goto(base + "/?theme=netrunner&scene=cards&step=99");
  const search = page.getByRole("button", { name: "Search conversations" });
  await search.waitFor();
  assert.equal(requested.size, 0, "None of the deferred panels should load on startup");
  await search.click();
  await page.getByPlaceholder("Search every conversation…").fill("caching");
  await page.keyboard.press("Escape");
  await page.locator(".local-ai-preferences-trigger").click();
  await page.getByRole("heading", { name: "Local AIs", exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await page.locator("button.system-status").click();
  await page.getByRole("button", { name: "Processes", exact: true }).click();
  await page.getByRole("heading", { name: /Processes on/ }).waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Settings", exact: true }).first().click();
  await page.getByText("Search by meaning (experimental)").waitFor({ state: "attached" });
  await page.locator(".settings-modal nav button").filter({ hasText: "App and updates" }).first().click();
  await page.getByRole("button", { name: /Connect my repository|Change repository/ }).click();
  await page.locator("#update-source-title").waitFor();
  assert.deepEqual(requested, new Set(panels));
  assert.deepEqual(errors, []);
  console.log("Five panels loaded on demand");
} finally {
  await browser?.close();
  await server.close();
}
