// Run after npm run build. Uses only the demo and a fresh browser profile.
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { preview } from "vite";
import { HARNESS_KEY, references } from "../src/council-harnesses.ts";

const playwright = process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? await import(pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href)
  : await import("playwright");
const server = await preview({ preview: { host: "127.0.0.1", port: 0, strictPort: false } });
let browser;
try {
  browser = await playwright.chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, reducedMotion: "reduce" });
  const errors = [];
  const releaseChecks = [];
  page.on("request", (request) => {
    if (/^https:\/\/api\.github\.com\/repos\/[^/]+\/[^/]+\/(releases|actions)/.test(request.url())) releaseChecks.push(request.url());
  });
  page.on("pageerror", (error) => errors.push(error.message));
  const saved = () => page.evaluate((key) => JSON.parse(localStorage.getItem(key)) ?? [], HARNESS_KEY);
  const assignments = async () => Object.fromEntries((await saved()).map((item) => [item.name, item.agent]));
  const button = (name, root = page) => root.getByRole("button", { name, exact: typeof name === "string" });
  const dialog = page.locator("dialog.council-harnesses");
  const pilot = (name, root = dialog) => button(name ? `Choose Pilot Ai for ${name}` : "Choose Pilot Ai", root);
  const menu = page.getByRole("menu").filter({ has: page.getByRole("menuitemradio") });
  const option = (id) => menu.getByRole("menuitemradio").and(page.locator(`[value="${id}"]`));
  const choose = async (trigger, agent) => {
    await trigger.click();
    await option(agent).click();
    await menu.waitFor({ state: "hidden" });
  };
  const checkPilot = async (trigger, agent, unavailable = false) => {
    await trigger.press("Enter");
    const checked = menu.getByRole("menuitemradio", { checked: true });
    assert.equal(await checked.getAttribute("value"), agent);
    assert.equal(await checked.isDisabled(), unavailable);
    if (unavailable) assert.match(await checked.innerText(), /unavailable/i);
    assert.equal(await trigger.getAttribute("aria-expanded"), "true");
    await page.keyboard.press("Escape");
    await menu.waitFor({ state: "hidden" });
    assert.equal(await trigger.getAttribute("aria-expanded"), "false");
    assert.ok(await trigger.evaluate((element) => element === document.activeElement));
  };
  const open = async (scene) => {
    await page.goto(server.resolvedUrls.local[0] + "?step=0&theme=netrunner&scene=" + scene);
    await page.locator(".agents .agent").first().waitFor();
  };

  await open("local");
  await page.locator(".harness-list-toggle").click();
  const switchBlade = page.getByRole("list", { name: "Built-in harnesses" });
  assert.equal(await switchBlade.locator(".switchblade-version").innerText().then((s) => s.trim()), "v0.6.1");
  await pilot("SwitchBlade", switchBlade).press("Enter");
  await menu.getByRole("menuitem", { name: /Run or manage/ }).click();
  await dialog.getByRole("heading", { name: /SwitchBlade v0\.6\.1/ }).waitFor();
  assert.ok(await dialog.getByRole("checkbox", { name: "Update SwitchBlade automatically" }).isChecked());
  assert.ok(await button("Check for updates", dialog).isEnabled());
  await button("Check for updates", dialog).click();
  const source = page.getByRole("dialog", { name: "Consilium updates" });
  await source.waitFor();
  assert.equal(await source.locator("input").inputValue(), "");
  assert.deepEqual(releaseChecks, []);
  await button("Cancel", source).click();
  await button("Close harnesses", dialog).click();
  await page.locator(".harness-list-toggle").click();
  await button("Add an AI, device or harness").click();
  await button(/Add New Harnesses/).click();
  await pilot("Game Development").press("ArrowDown");
  const cloud = menu.getByRole("group", { name: "Cloud AIs" });
  const local = menu.getByRole("group", { name: "Local AIs" });
  await cloud.getByRole("menuitemradio", { name: /ChatGPT/ }).waitFor();
  await cloud.getByRole("menuitemradio", { name: /Claude/ }).waitFor();
  await local.getByRole("menuitemradio", { name: /Qwen Coder/ }).waitFor();
  await menu.getByRole("menuitemradio", { name: "No pilot assigned" }).waitFor();
  await page.keyboard.press("Home");
  await page.keyboard.press("Enter");
  await checkPilot(pilot("Code Analysis"), "");
  await choose(pilot("Code Analysis"), "qwen");
  assert.deepEqual(await saved(), []);
  await button("Add Game Development to Council", dialog).click();
  await checkPilot(pilot("Game Development"), "gpt");
  await button(/Add harness/, dialog).click();
  await checkPilot(pilot("Code Analysis"), "qwen");
  await pilot("Code Analysis").press("ArrowDown");
  await page.keyboard.press("Tab");
  await menu.waitFor({ state: "hidden" });
  assert.ok(await button("Add Code Analysis to Council", dialog).evaluate((el) => el === document.activeElement));
  await button("Add Code Analysis to Council", dialog).click();
  await checkPilot(pilot("Code Analysis"), "qwen");
  await choose(pilot("Code Analysis"), "");
  assert.deepEqual(await assignments(), { "Game Development": "gpt", "Code Analysis": "" });
  await choose(pilot("Code Analysis"), "qwen");
  await button(/Add harness/, dialog).click();
  await button(/Create custom harness/, dialog).click();
  await dialog.getByLabel("Name", { exact: true }).fill("Level checklist");
  await dialog.getByLabel("Reusable instructions").fill("Check level transitions.");
  await choose(pilot(), "claude");
  await button("Add to Council", dialog).click();
  await checkPilot(pilot("Level checklist"), "claude");
  await button("Edit", dialog).click();
  await choose(pilot("Level checklist"), "gpt");
  await button("Cancel", dialog).click();
  await checkPilot(pilot("Level checklist"), "claude");

  // Cover every demo adapter and reference, leaving one of each to add from its own catalogue.
  const expected = { "Game Development": "gpt", "Code Analysis": "qwen", "Level checklist": "claude" };
  await button(/Add harness/, dialog).click();
  const catalog = dialog.getByLabel("App or catalogue harness");
  await catalog.locator('option[value^="app:"]').first().waitFor({ state: "attached" });
  const entries = await catalog.locator('option:not([value=""])').evaluateAll((options) =>
    options.map((o) => ({ id: o.value, name: o.label.split(" · ")[0] })));
  assert.equal(entries.filter(({ id }) => id.startsWith("reference:")).length, references.length);
  for (const { id, name } of entries) {
    if (id === references[0].id || name === "Godot") continue;
    const reference = id.startsWith("reference:");
    const agent = reference ? "qwen" : "gpt";
    await catalog.selectOption(id);
    await choose(pilot(name), agent);
    assert.deepEqual(await assignments(), expected);
    await button("Add to Council", dialog).click();
    await dialog.getByRole("heading", { name, exact: true }).waitFor();
    expected[name] = agent;
    if (reference) assert.equal(await button("Run harness", dialog).count(), 1);
    await button(/Add harness/, dialog).click();
  }
  await button("Close harnesses", dialog).click();

  await page.locator(".red-team-toggle").click();
  const cards = page.locator(".red-team-harness");
  assert.equal(await cards.count(), references.length);
  for (const card of references) assert.equal(await pilot(card.name, cards).count(), 1);
  await choose(pilot(references[0].name, cards), "claude");
  expected[references[0].name] = "claude";
  const redTeam = page.getByRole("region", { name: "Red Team AI" });
  const locals = redTeam.getByRole("list", { name: "Local AIs", exact: true });
  await page.setViewportSize({ width: 760, height: 520 });
  await button("Local AIs (1)", redTeam).click();
  assert.deepEqual(await locals.locator("strong").allTextContents(), ["Qwen Coder"]);
  await button("Turn Off Qwen Coder", locals).click({ trial: true });
  await page.setViewportSize({ width: 1280, height: 800 });
  await button("Turn off all local AIs").click();
  await button("Turn On Qwen Coder", locals).waitFor();
  assert.equal(await locals.locator("small").innerText(), "Off");
  assert.deepEqual(await assignments(), expected);
  await button("Turn on all local AIs").click();
  await button("Turn Off Qwen Coder", locals).waitFor();
  assert.deepEqual(await assignments(), expected);
  await page.locator(".red-team-toggle").click();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await button("Tools and terminal", page.getByRole("navigation", { name: "Settings sections" })).click();
  const apps = page.locator(".app-harness");
  await apps.locator(":scope > summary").click();
  const godot = pilot("Godot", apps);
  await godot.waitFor();
  const rows = apps.locator(".tool-list").first().locator(":scope > li");
  assert.equal(await rows.count(), entries.filter(({ id }) => id.startsWith("app:")).length);
  for (const row of await rows.all()) {
    const name = await row.locator(".tool-head b").innerText();
    assert.equal(await pilot(name, row).count(), 1);
  }
  await choose(godot, "gpt");
  await choose(godot, "qwen");
  expected.Godot = "qwen";
  await page.reload();
  await page.locator(".harness-list-toggle").click();
  const list = page.getByRole("list", { name: "Saved harnesses" });
  const game = pilot("Game Development", list);
  await game.waitFor();
  assert.deepEqual(await assignments(), expected);
  assert.equal(await list.getByRole("listitem").count(), Object.keys(expected).length);
  for (const name of Object.keys(expected)) assert.equal(await pilot(name, list).count(), 1);

  // Also check a row outside the initially visible scroll area.
  await pilot("Godot", list).hover();
  const manage = menu.getByRole("menuitem", { name: /Run or manage/ });
  await manage.click();
  await dialog.getByText(/App not found/).waitFor();
  await dialog.getByLabel("Task", { exact: true }).fill("Test this level.");
  assert.ok(await button("Run harness", dialog).isDisabled());
  await page.keyboard.press("Escape");
  await game.press("ArrowDown");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await dialog.waitFor();
  assert.deepEqual(await assignments(), { ...expected, "Game Development": "" });
  await page.keyboard.press("Escape");
  await game.hover();
  await menu.getByRole("menuitemradio", { name: /Qwen Coder/ }).click();
  await dialog.waitFor();
  await checkPilot(pilot("Game Development"), "qwen");
  await dialog.getByLabel("Task", { exact: true }).fill("Test jumping on a moving platform.");
  await button("Run harness", dialog).click();
  await page.getByText(/Test jumping on a moving platform/).first().waitFor();
  assert.match(await page.locator(".main").innerText(), /@qwen Run the Game Development harness/);
  assert.ok(!JSON.stringify(await saved()).includes("Test jumping"));

  await open("build");
  await page.locator(".harness-list-toggle").click();
  await game.focus();
  await page.keyboard.press("Enter");
  await manage.click();
  await checkPilot(pilot("Game Development"), "qwen", true);
  await dialog.getByLabel("Task", { exact: true }).fill("Check the landing.");
  assert.ok(await button("Run harness", dialog).isDisabled());

  // Step one has Qwen writing. A failed background refresh must not hide the
  // powered pilot or prevent a fresh check when the human runs SwitchBlade.
  await page.evaluate((key) => localStorage.setItem(key, JSON.stringify([
    { id: "super", kind: "builtin", name: "SwitchBlade", agent: "qwen" },
  ])), HARNESS_KEY);
  await page.goto(server.resolvedUrls.local[0] + "?step=1&theme=netrunner&scene=local&stalePilot");
  await page.locator(".harness-list-toggle").click();
  await pilot("SwitchBlade", switchBlade).press("Enter");
  await manage.click();
  await checkPilot(pilot("SwitchBlade"), "qwen");
  await dialog.getByText(/check Qwen Coder again before sending/).waitFor();
  await dialog.getByText(/The Council keeps working/).waitFor();
  assert.ok(await button("Run harness", dialog).isDisabled());
  await dialog.getByLabel("Task", { exact: true }).fill("17.5% of 360");
  await button("Run harness", dialog).click();
  const submitted = page.getByText("@qwen /switchblade 17.5% of 360", { exact: true }).and(page.locator(".main .line"));
  await submitted.waitFor();
  assert.equal(await submitted.count(), 1);
  assert.deepEqual(await assignments(), { SwitchBlade: "qwen" });

  // A mirrored source must never receive the prompt. A draft also prevents
  // the automatic switch, even after the local run was accepted.
  for (const draft of ["Keep this unsent", ""]) {
    await page.goto(server.resolvedUrls.local[0] + "?step=0&theme=netrunner&scene=local&mirroredHarness");
    const composer = page.locator("[data-draft]");
    // Step zero seeds the composer. Explicitly clear it for the no-draft case.
    await composer.fill(draft);
    await page.locator(".harness-list-toggle").click();
    await pilot("SwitchBlade", switchBlade).press("Enter");
    await manage.click();
    await dialog.getByText(/Another computer owns this chat/).waitFor();
    assert.equal(await dialog.locator("bdi").innerText(), "/projects");
    await dialog.getByLabel("Task", { exact: true }).fill("17.5% of 360");
    await button("Run in new local chat", dialog).click();
    await dialog.waitFor({ state: "hidden" });
    if (draft) {
      await page.getByText(/Harness started in/).waitFor();
      assert.equal(await composer.inputValue(), draft);
      assert.equal(await submitted.count(), 0);
    } else {
      await submitted.waitFor();
      assert.equal(await submitted.count(), 1);
    }
  }
  assert.deepEqual(errors, []);
  console.log("Council harness browser checks passed.");
} finally {
  await browser?.close();
  await server.close();
}
