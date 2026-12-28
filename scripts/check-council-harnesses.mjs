// Run after npm run build. Uses only the demo and a fresh browser profile.
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { preview } from "vite";
import { HARNESS_KEY } from "../src/council-harnesses.ts";

const playwright = process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? await import(pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href)
  : await import("playwright");
const server = await preview({ preview: { host: "127.0.0.1", port: 0, strictPort: false } });
let browser;
try {
  browser = await playwright.chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: "reduce" });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const saved = () => page.evaluate((key) => JSON.parse(localStorage.getItem(key)), HARNESS_KEY);
  const button = (name, root = page) => root.getByRole("button", { name });
  const dialog = page.locator("dialog.council-harnesses");
  const pilot = dialog.getByLabel("Choose Pilot AI");
  const open = async (scene) => {
    await page.goto(server.resolvedUrls.local[0] + "?step=0&theme=netrunner&scene=" + scene);
    await page.locator(".agents .agent").first().waitFor();
  };

  await open("local");
  await button("Add an AI, device or harness").click();
  await button(/Add New Harnesses/).click();
  await pilot.selectOption("gpt");
  await button(/Game Development/, dialog).click();
  assert.equal(await pilot.inputValue(), "gpt");
  await button(/Add harness/, dialog).click();
  await button(/Code Analysis/, dialog).click();
  await pilot.selectOption("qwen");
  await button(/Add harness/, dialog).click();
  await button(/Create custom harness/, dialog).click();
  await dialog.getByLabel("Name", { exact: true }).fill("Level checklist");
  await dialog.getByLabel("Reusable instructions").fill("Check level transitions.");
  await pilot.selectOption("claude");
  await button("Add to Council", dialog).click();
  await button("Close harnesses").click();

  await page.locator(".red-team-toggle").click();
  const cards = page.locator(".red-team-harness");
  assert.equal(await cards.locator(".pilot-picker select").count(), 4);
  await cards.first().getByLabel("Choose Pilot AI").selectOption("claude");
  await page.locator(".red-team-toggle").click();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const apps = page.locator(".app-harness");
  await apps.locator(":scope > summary").click();
  const godot = apps.getByLabel("Choose Pilot AI for Godot");
  await godot.waitFor();
  const rows = apps.locator(".tool-list").first().locator(":scope > li");
  assert.ok(await rows.count() > 1);
  assert.equal(await rows.count(), await apps.locator(".pilot-picker select").count());
  await godot.selectOption("gpt");
  await godot.selectOption("qwen");
  await page.reload();
  const game = button("Game Development settings");
  await game.waitFor();
  assert.deepEqual((await saved()).map((item) => item.agent), ["gpt", "qwen", "claude", "claude", "qwen"]);
  const list = page.getByRole("list", { name: "Saved harnesses" });
  assert.equal(await list.getByRole("listitem").count(), 5);

  // Also check a row outside the initially visible scroll area.
  await button("Godot settings").hover();
  const flyout = page.locator(".council-control-panel").filter({ hasText: "Choose Pilot AI" });
  await button(/Run or manage/, flyout).click();
  await dialog.getByText(/App not found/).waitFor();
  await dialog.getByLabel("Task", { exact: true }).fill("Test this level.");
  assert.ok(await button("Run harness", dialog).isDisabled());
  await page.keyboard.press("Escape");
  await game.hover();
  await button(/Qwen Coder/, flyout).click();
  await dialog.waitFor();
  assert.equal(await pilot.inputValue(), "qwen");
  await dialog.getByLabel("Task", { exact: true }).fill("Test jumping on a moving platform.");
  await button("Run harness", dialog).click();
  await page.getByText(/Test jumping on a moving platform/).first().waitFor();
  assert.match(await page.locator(".main").innerText(), /@qwen Run the Game Development harness/);
  assert.ok(!JSON.stringify(await saved()).includes("Test jumping"));

  await open("build");
  await game.focus();
  await page.keyboard.press("Enter");
  await button(/Run or manage/, flyout).click();
  assert.equal(await pilot.inputValue(), "qwen");
  assert.ok(await pilot.locator("option:checked").isDisabled());
  await dialog.getByLabel("Task", { exact: true }).fill("Check the landing.");
  assert.ok(await button("Run harness", dialog).isDisabled());
  assert.deepEqual(errors, []);
  console.log("Council harness browser checks passed.");
} finally {
  await browser?.close();
  await server.close();
}
