// Run after npm run build. Uses demo data, simulated local power and a fresh browser profile.
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { createServer, preview } from "vite";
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
  await button("Modules").click();
  const modules = page.getByRole("dialog", { name: "Modules", exact: true });
  await button("Harness pilots", modules).click();
  await modules.waitFor({ state: "hidden" });
  await pilot("Game Development").waitFor();
  assert.deepEqual(await saved(), []);
  await button("Close harnesses", dialog).click();
  await page.locator(".harness-list-toggle").click();
  const switchBlade = page.getByRole("list", { name: "Built-in harnesses" });
  assert.equal(await switchBlade.locator(".switchblade-version").innerText().then((s) => s.trim()), "v0.2.0");
  await pilot("SwitchBlade", switchBlade).press("Enter");
  await menu.getByRole("menuitem", { name: /Run or manage/ }).click();
  await dialog.getByRole("heading", { name: /SwitchBlade v0\.2\.0/ }).waitFor();
  assert.ok(await button("Check for updates", dialog).isEnabled());
  await button("Check for updates", dialog).click();
  const source = page.getByRole("dialog", { name: "Consilium updates" });
  await source.waitFor();
  assert.equal(await source.locator("input").inputValue(), "");
  assert.deepEqual(releaseChecks, []);
  await button("Cancel", source).click();
  await choose(pilot("SwitchBlade"), "gpt");
  await dialog.getByLabel("Task", { exact: true }).fill("2 + 3");
  assert.ok(await button("Run harness", dialog).isEnabled());
  await choose(pilot("SwitchBlade"), "");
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
    if (reference) {
      assert.ok(await button("Run harness", dialog).isDisabled());
      assert.equal(await button("Review evidence", dialog).count(), 0);
    }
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
  await cards.nth(1).getByRole("button", { name: "Run" }).waitFor();
  await button("Defensive Review", redTeam).click();
  await choose(pilot("Defensive Review"), "qwen");
  expected["Defensive Review"] = "qwen";
  await dialog.getByLabel("Evidence to review").fill("Check the existing report.");
  await dialog.getByText(/Review evidence will turn on Qwen Coder first/).waitFor();
  assert.ok(await button("Review evidence", dialog).isEnabled());
  assert.equal(await dialog.getByRole("region", { name: "Review result" }).count(), 0);
  await button("Review evidence", dialog).click();
  await dialog.getByRole("region", { name: "Review result" }).filter({ hasText: /Demo review by @qwen/ }).waitFor();
  await button("Close harnesses", dialog).click();
  assert.ok(!(await page.locator(".main").innerText()).includes("Check the existing report."));
  await button("Turn Off Qwen Coder", locals).waitFor();
  await button("Turn off all local AIs").click();
  await button("Turn On Qwen Coder", locals).waitFor();
  await button("Turn on all local AIs").click();
  await button("Turn Off Qwen Coder", locals).waitFor();
  assert.deepEqual(await assignments(), expected);
  await page.locator(".red-team-toggle").click();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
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
  await button("Turn off all local AIs").click();
  await button("Turn On Qwen Coder").first().waitFor();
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
  await dialog.getByText(/Run harness will turn on Qwen Coder first/).waitFor();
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

  await open("local");
  await button("Add an AI, device or harness").click();
  await button(/^Add an AI /).click();
  const roster = page.getByRole("dialog", { name: "Add an AI" });
  const claude = roster.locator(".member-row").filter({ has: page.getByText("Claude", { exact: true }) });
  page.once("dialog", (confirm) => confirm.accept());
  await button("remove", claude).click();
  await claude.waitFor({ state: "hidden" });
  await button("Done", roster).click();
  await page.locator(".red-team-toggle").click();
  await button("Defensive Review", redTeam).click();
  await choose(pilot("Defensive Review"), "claude");
  const task = "Review the supplied access-control report.";
  const evidence = dialog.getByLabel("Evidence to review", { exact: true });
  await evidence.fill(task);
  const connect = button("Add Claude to Council", dialog);
  const run = button("Review evidence", dialog);
  assert.ok(await run.isDisabled());
  let consent;
  page.once("dialog", async (confirm) => {
    consent = confirm.message();
    await confirm.dismiss();
  });
  await connect.click();
  assert.match(consent, /conversation so far.*Anthropic/);
  assert.ok(await connect.isVisible());
  assert.ok(await run.isDisabled());
  page.once("dialog", (confirm) => confirm.accept());
  await connect.click();
  await connect.waitFor({ state: "hidden" });
  assert.ok(await run.isEnabled());
  assert.equal(await page.locator(".main").getByText(task, { exact: true }).count(), 0);
  await run.click();
  const result = dialog.getByRole("region", { name: "Review result" });
  await result.waitFor();
  assert.match(await result.innerText(), /Demo review by @claude/);
  await button("Close harnesses", dialog).click();
  assert.ok(!(await page.locator(".main").innerText()).includes(task));
  assert.ok(!JSON.stringify(await saved()).includes(task));

  await cards.first().getByRole("button", { name: "Run" }).click();
  await dialog.getByLabel("Task", { exact: true }).fill("Review local auth checks.");
  await button("Run harness", dialog).click();
  await page.getByText(/Review local auth checks/).first().waitFor();
  assert.match(await page.locator(".main").innerText(), /@claude Run the Artex harness/);
  await button("Modules").click();
  await button("Harness pilots", modules).click();
  await dialog.getByText("Assign one pilot across harnesses", { exact: true }).click();
  const apply = button("Apply assignments", dialog);
  const replace = dialog.getByRole("checkbox", { name: "Replace existing pilot assignments" });
  const before = await assignments();
  await choose(pilot("all harnesses"), "gpt");
  assert.deepEqual(await assignments(), before);
  await apply.click();
  assert.deepEqual(await assignments(), { ...before, SwitchBlade: "gpt" });
  await replace.check();
  await apply.click();
  assert.ok(await apply.isDisabled());
  await page.reload();
  const final = await saved();
  assert.ok(final.every((h) => h.agent === "gpt"));
  assert.equal(final.length, Object.keys(before).length + 1);
  assert.equal(final.find((h) => h.kind === "custom").instructions, "Check level transitions.");
  assert.ok(!JSON.stringify(final).includes("Review local auth checks"));
  await checkPilotStartup(page);
  assert.deepEqual(errors, []);
  console.log("Council harness browser checks passed.");
} finally {
  await browser?.close();
  await server.close();
}

// Render the real dialog with a controllable power request. No model or native command is started.
async function checkPilotStartup(page) {
  let body;
  const fixture = await createServer({
    server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false, watch: null },
    plugins: [{
      name: "pilot-startup-test",
      configureServer(server) {
        server.middlewares.use("/pilot-test.html", (_req, res) => {
          res.setHeader("Content-Type", "text/html");
          res.end(body);
        });
      },
    }],
  });
  try {
    await fixture.listen();
    const url = fixture.resolvedUrls.local[0] + "pilot-test.html";
    body = await fixture.transformIndexHtml("/pilot-test.html", `<!doctype html>
      <html><head><link rel="icon" href="data:,"></head><body><div id="root"></div><script type="module">
      import { createElement } from "react";
      import { createRoot } from "react-dom/client";
      import { api } from "/src/api";
      import { SUPER_HARNESS, configuredPilotBlocker } from "/src/council-harnesses";
      import Harnesses from "/src/CouncilHarnesses";
      import "/src/styles.css";
      import "/src/council-harnesses.css";
      const root = createRoot(document.querySelector("#root"));
      const test = window.pilotTest = { starts: [], sent: [], chat: "a", power: "off", refreshes: 0, render };
      const harness = { ...SUPER_HARNESS, agent: "local" };
      const pilot = { id: "local", name: "Local pilot", member: true, local_model: true, access: "chat" };
      api.appHarness = async () => ({ adapters: [] });
      api.localPowerOn = async (id, force, chat) => {
        test.starts.push([id, force, chat]);
        if (test.delay) await new Promise(resolve => { test.resume = resolve; });
        else if (!force) return { id, state: "off", detail: "Low memory", short_by_mb: 100, freed: [], top_apps: [] };
        test.power = "on";
        return { id, state: "on" };
      };
      function render() {
        const agents = [{ ...pilot, local_power: test.power, available: test.power === "on" }];
        const saved = [test.reassign ? { ...harness, agent: "" } : harness];
        root.render(test.closed ? null : createElement(Harnesses, {
          initial: harness.id, pilots: { agents, saved }, conversation: test.chat, workspace: null, busy: false,
          pilotBlocker: agent => configuredPilotBlocker(agent, [], false),
          refreshPilots: async () => { test.refreshes++; render(); },
          launch: async (...args) => { test.sent.push(args); },
          close: () => { test.closed = true; render(); },
        }));
      }
      render();
      </script></body></html>`);
    const run = page.getByRole("button", { name: "Run harness", exact: true });
    const warning = page.getByRole("alertdialog");
    const open = async () => {
      await page.goto(url);
      await page.getByLabel("Task", { exact: true }).fill("Check the total.");
    };
    const twice = (button) => button.evaluate((el) => { el.click(); el.click(); });
    await open();
    await twice(run);
    await warning.getByRole("button", { name: "Cancel" }).click();
    await page.waitForFunction(() => document.activeElement?.textContent === "Run harness");
    assert.deepEqual(await page.evaluate(() => [pilotTest.starts, pilotTest.sent]), [[["local", false, "a"]], []]);
    await run.click();
    await twice(warning.getByRole("button", { name: "Start anyway" }));
    await page.waitForFunction(() => pilotTest.closed);
    assert.deepEqual(await page.evaluate(() => pilotTest.starts.map((call) => call[1])), [false, false, true]);
    assert.deepEqual(await page.evaluate(() => pilotTest.sent), [["local", "/switchblade Check the total."]]);

    for (const change of ["close", "chat", "pilot"]) {
      await open();
      await page.evaluate(() => { pilotTest.delay = true; });
      await twice(run);
      await page.waitForFunction(() => !!pilotTest.resume);
      if (change === "close") await page.getByRole("button", { name: "Close harnesses" }).click();
      else await page.evaluate((change) => {
        if (change === "chat") pilotTest.chat = "b";
        else pilotTest.reassign = true;
        pilotTest.render();
      }, change);
      await page.evaluate(() => pilotTest.resume());
      await page.waitForFunction(() => pilotTest.refreshes === 1);
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      assert.deepEqual(await page.evaluate(() => [pilotTest.starts, pilotTest.sent]), [[["local", false, "a"]], []], change);
    }
  } finally {
    await fixture.close();
  }
}
