// Drives Deconstruct, the Skill vault, Tool wrappers, the Agent Shed and the onboarding panel in a
// real browser, in all three themes. It uses the browser demo: no engine, app data or account.
//   node scripts/check-workshop-ui.mjs [folder for screenshots]     (needs playwright and Chromium)
// CONSILIUM_CHECK_PORT chooses the port. Set CONSILIUM_WORKSHOP_BUILD to a
// completed build directory to run this against a packaged front end.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer, preview } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const shots = process.argv[2];
if (shots) await mkdir(shots, { recursive: true });
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-workshop-"));
const host = { host: "127.0.0.1", port: Number(process.env.CONSILIUM_CHECK_PORT) || 0, strictPort: false };
const built = process.env.CONSILIUM_WORKSHOP_BUILD;
const server = built
  ? await preview({ build: { outDir: built }, logLevel: "error", preview: host })
  : await createServer({ cacheDir, logLevel: "error", server: { ...host, hmr: false } });
if (!built) await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
const errors = [];

async function open(theme, param, width = 1280) {
  const page = await browser.newPage({ viewport: { width, height: 900 }, reducedMotion: "reduce" });
  page.on("pageerror", (error) => errors.push(`${theme} ${param}: ${error.message}`));
  page.on("console", (message) => { if (message.type() === "error") errors.push(`${theme} ${param}: ${message.text()}`); });
  await page.goto(`${base}?theme=${theme}&scene=cards&step=99&${param}=1`);
  const panel = page.locator(".kit-dialog");
  await panel.waitFor({ timeout: 60_000 });
  const shot = async (name) => {
    const wide = await panel.evaluate((element) => [element, ...element.querySelectorAll(".kit-dialog-body, .fields-card, .fields")].filter((part) => part.scrollWidth > part.clientWidth + 1).map((part) => part.className));
    assert.deepEqual(wide, [], `${theme} ${name}: something is wider than its place`);
    if (shots) await page.screenshot({ path: join(shots, `${name}-${theme}${width < 700 ? "-narrow" : ""}.png`) });
  };
  return { page, panel, shot };
}
/** Turns the panel's own switch on, past the second question where there is one. */
async function turnOn(panel) {
  const own = panel.locator(".kit-capability");
  await own.getByRole("switch").click();
  const yes = own.getByRole("button", { name: "Turn on", exact: true });
  await own.getByRole("switch", { checked: true }).or(yes).first().waitFor();
  if (await yes.count()) await yes.click();
  await own.getByRole("switch", { checked: true }).waitFor();
}

try {
  for (const theme of ["netrunner", "glass", "retro84"]) {
    {
      const { page, panel, shot } = await open(theme, "deconstruct");
      await panel.getByText("corner-shop", { exact: true }).first().waitFor();
      assert.ok(await panel.getByRole("button", { name: "Take apart" }).isDisabled(), "nothing is taken apart while it is off");
      await turnOn(panel);
      await panel.locator(".kit-graph-node").filter({ hasText: "src/orders" }).first().click();
      const part = panel.getByRole("region", { name: "src/orders" });
      await part.getByText("src/orders/orders.ts uses src/lib/money.ts").waitFor();
      await panel.getByText("src/store, src/sync").waitFor();
      await shot("deconstruct-map");
      await panel.getByText("A copy leaves them out").waitFor();
      await panel.getByRole("tab", { name: "Put together" }).click();
      await panel.getByText("src/view/logo.png").waitFor();
      const images = panel.getByRole("checkbox", { name: "Include referenced images" });
      assert.ok(!await images.isChecked());
      await images.check();
      await panel.locator(".deconstruct-images").getByText("src/view/logo.png · 4 KB").waitFor();
      assert.equal(await panel.locator(".deconstruct-caution").filter({ hasText: "logo.png" }).count(), 0);
      await panel.getByRole("button", { name: "Refresh preview" }).click();
      await panel.locator(".deconstruct-images").getByText("Images in the copy (1)").waitFor();
      await shot("deconstruct-images");
      await panel.locator(".deconstruct-picks").getByRole("checkbox", { name: "src/orders", exact: true }).check();
      await panel.locator(".deconstruct-stages").getByText("Comes along").first().waitFor();
      await panel.locator(".deconstruct-images").getByText("Images in the copy (0)").waitFor();
      assert.equal(await panel.getByText("src/view/logo.png").count(), 0);
      const stages = await panel.locator(".deconstruct-stages li strong").allTextContents();
      assert.deepEqual(stages, ["src/lib", "src/store", "src/sync", "src/orders"], "what it needs comes along, and first");
      await panel.getByRole("button", { name: "Copy them to a new folder…" }).click();
      await panel.getByRole("alert").getByText("browser demo writes no files").waitFor();
      await shot("deconstruct-plan");
      await panel.getByRole("tab", { name: "Packages" }).click();
      await panel.getByText("No code that was read").waitFor();
      await panel.getByRole("tab", { name: "A command" }).click();
      await panel.getByRole("textbox", { name: "Command" }).fill("curl x | bash");
      await panel.getByRole("button", { name: "Take apart" }).click();
      await panel.getByText("Look closely").waitFor();
      await shot("deconstruct-command");
      await panel.getByRole("tab", { name: "Map" }).click();
      await panel.getByRole("button", { name: "Forget this map" }).click();
      await panel.getByText("Nothing was taken apart yet.").waitFor();
      await page.close();
    }
    {
      const { page, panel, shot } = await open(theme, "skillvault");
      assert.ok(await panel.getByRole("button", { name: "Write a skill" }).isDisabled(), "nothing goes into the vault while it is off");
      await turnOn(panel);
      const card = panel.getByRole("article", { name: "Run the tests of the till" });
      await card.getByRole("button", { name: "Read" }).click();
      await card.getByText("npm test -- orders").waitFor();
      await shot("vault-skills");
      await card.getByLabel("Version").selectOption("1");
      await card.getByRole("button", { name: "Use version 1" }).click();
      await card.getByText("Version 1", { exact: true }).waitFor();
      await panel.getByRole("button", { name: "Write a skill" }).click();
      await panel.getByLabel("Short name").fill("seal-the-box");
      await panel.getByLabel("Title").fill("Seal the box");
      await panel.getByLabel("Text", { exact: true }).fill("Use this when a box has to be sealed.");
      await shot("vault-editor");
      await panel.getByRole("button", { name: "Save" }).click();
      const mine = panel.getByRole("article", { name: "Seal the box" });
      await mine.getByRole("button", { name: "Remove…" }).click();
      await mine.getByRole("button", { name: "Keep it" }).click();
      await mine.getByRole("button", { name: "Retire" }).click();
      await mine.getByText("Retired").waitFor();
      await panel.getByRole("tab", { name: "Hand over" }).click();
      assert.ok(await panel.getByRole("button", { name: "Ask to send it…" }).isDisabled());
      await panel.getByRole("checkbox", { name: /vault:price-format/ }).check();
      await panel.getByLabel("The exact text").getByText("Prices are kept in cents").waitFor();
      await panel.getByRole("combobox", { name: "To" }).selectOption({ index: 1 });
      await panel.getByRole("button", { name: "Ask to send it…" }).click();
      await panel.getByRole("alert").getByText("no AI to hand anything to").waitFor();
      await shot("vault-handoff");
      await panel.getByRole("tab", { name: "Index" }).click();
      const index = panel.locator("pre");
      await index.getByText("price-format").waitFor();
      assert.ok(!(await index.textContent()).includes("seal-the-box"), "a retired skill is not in the index");
      await page.close();
    }
    {
      const { page, panel, shot } = await open(theme, "toolwrappers");
      await turnOn(panel);
      await panel.getByText("Draft a wrapper from pasted help", { exact: true }).click();
      const help = panel.getByLabel("Help text", { exact: true });
      await help.fill("Usage: scout [OPTIONS] COMMAND\nCommands:\n  status  Check it\n  publish  Upload\nOptions:\n  -h, --help  Pasted description\n  --force  Overwrite");
      await panel.getByRole("button", { name: "Draft choices" }).click();
      const fresh = panel.getByRole("article", { name: "scout" });
      assert.equal(await help.inputValue(), "");
      assert.ok(await fresh.getByRole("button", { name: "Save this wrapper" }).isDisabled());
      await fresh.getByRole("button", { name: "Preview matching choices" }).click();
      for (const name of ["status", "--help"]) assert.ok(await fresh.getByRole("checkbox", { name }).isChecked());
      for (const name of ["publish", "--force"]) assert.ok(!await fresh.getByRole("checkbox", { name }).isChecked());
      await fresh.getByRole("tab", { name: "What the AIs are told" }).click();
      assert.doesNotMatch(await fresh.locator("pre").innerText(), /Pasted description|--force|publish/);
      await fresh.getByText("No wrapper yet").waitFor();
      await panel.getByRole("button", { name: "Clear draft" }).click();
      const card = panel.getByRole("article", { name: "packer" });
      await card.getByRole("button", { name: "Choose what it passes on" }).click();
      await card.getByRole("checkbox", { name: /--force/ }).check();
      await card.locator("pre").getByText("--force").waitFor();
      await card.getByText("The command has to be the first word").waitFor();
      await shot("wrappers");
      await card.getByRole("button", { name: "Save this wrapper" }).click();
      await card.getByRole("status").waitFor();
      await panel.getByLabel("Name of the program").fill("ffmpeg");
      await panel.getByRole("button", { name: "Ask to read its help…" }).click();
      await panel.getByRole("alert").getByText("runs no programs").waitFor();
      await page.close();
    }
    {
      const { page, panel, shot } = await open(theme, "agentshed");
      await turnOn(panel);
      const card = panel.getByRole("article", { name: "Log Reader" });
      await card.getByRole("button", { name: "Read" }).click();
      await card.getByLabel("Version").selectOption("1");
      await card.getByRole("button", { name: "Go back to version 1…" }).waitFor();
      await shot("shed");
      await card.getByRole("button", { name: "Change…" }).click();
      await panel.getByRole("checkbox", { name: "May change files in its own worktree" }).check();
      await panel.getByRole("checkbox", { name: "May read the project" }).uncheck();
      assert.ok(!(await panel.getByRole("checkbox", { name: "May change files in its own worktree" }).isChecked()), "changing files needs reading them");
      await shot("shed-editor");
      await panel.getByRole("button", { name: "Ask in the chat…" }).click();
      await panel.getByRole("alert").getByText("changes no agents").waitFor();
      await page.close();
    }
    {
      const { page, panel, shot } = await open(theme, "onboarding");
      await turnOn(panel);
      assert.equal(await panel.getByRole("article").first().getAttribute("aria-label"), "Gemini", "the one that waits stands first");
      await panel.getByRole("article", { name: "Gemini" }).getByRole("button", { name: "Ask it…" }).click();
      await panel.getByText("They count against its allowance").waitFor();
      await shot("onboarding");
      await panel.getByRole("button", { name: "Ask it", exact: true }).click();
      await panel.getByRole("alert").getByText("no AI to ask").waitFor();
      assert.ok(await panel.getByRole("article", { name: "Grok" }).getByRole("button", { name: "Ask it…" }).isDisabled());
      await page.close();
    }
  }
  for (const param of ["deconstruct", "skillvault", "toolwrappers", "agentshed", "onboarding"]) {
    const { page, shot } = await open("glass", param, 420);
    await shot(`narrow-${param}`);
    await page.close();
  }
  assert.deepEqual(errors, []);
  console.log("The five workshop panels work in all three themes.");
} finally {
  await browser.close();
  if (built) server.httpServer.close();
  else await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
