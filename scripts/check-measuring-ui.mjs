// Drives the panels of the measuring features in a real browser, in all three themes and in a
// narrow window. It uses the browser demo, so no engine, app data or account is touched.
//   node scripts/check-measuring-ui.mjs [folder for pictures]     (needs playwright and Chromium)
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const pictures = process.argv[2];
if (pictures) await mkdir(pictures, { recursive: true });
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-measuring-"));
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: Number(process.env.PORT ?? 0), strictPort: false, hmr: false } });
await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });
const errors = [];

async function open(theme, query, size = { width: 1280, height: 860 }) {
  const page = await browser.newPage({ viewport: size, reducedMotion: "reduce" });
  page.on("pageerror", (error) => errors.push(`${theme} ${query}: ${error.message}`));
  page.on("console", (message) => { if (message.type() === "error") errors.push(`${theme} ${query}: ${message.text()}`); });
  await page.goto(`${base}?theme=${theme}&scene=cards&step=99&${query}=1`);
  const dialog = page.locator(".kit-dialog");
  await dialog.waitFor();
  return { page, dialog };
}
/** Words that are too faint on what is really behind them, by the browser's own computed colours. */
const faint = (dialog) => dialog.evaluate((top) => {
  const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const rgba = (colour) => { canvas.clearRect(0, 0, 1, 1); canvas.fillStyle = colour; canvas.fillRect(0, 0, 1, 1); const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data; return [r, g, b, a / 255]; };
  const over = (front, back) => [0, 1, 2].map((i) => front[i] * front[3] + back[i] * (1 - front[3])).concat(1);
  const light = (c) => { const [r, g, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const out = [];
  for (const element of top.querySelectorAll("*")) {
    if (![...element.childNodes].some((node) => node.nodeType === 3 && node.textContent.trim()) || !element.getClientRects().length || element.closest(".visually-hidden, :disabled, .btn.primary, option")) continue;
    const behind = [];
    for (let up = element; up; up = up.parentElement) behind.unshift(rgba(getComputedStyle(up).backgroundColor));
    const back = behind.reduce((under, colour) => over(colour, under), [10, 10, 14, 1]);
    const front = over(rgba(getComputedStyle(element).color), back);
    const [low, high] = [light(front), light(back)].sort((a, b) => a - b), ratio = (high + 0.05) / (low + 0.05);
    if (ratio < 4.5) out.push(`${element.className || element.tagName}: “${element.textContent.trim().slice(0, 30)}” ${ratio.toFixed(2)}`);
  }
  return out;
});
const wide = (dialog) => dialog.locator(".kit-dialog-body").evaluate((body) => body.scrollWidth - body.clientWidth);
const flip = async (dialog, name) => {
  const box = dialog.getByRole("switch", { name });
  await box.click();
  const sure = dialog.getByRole("button", { name: "Turn on" });
  if (await sure.count()) await sure.click();
  await dialog.locator(`input[role="switch"]:checked, [role="switch"][aria-checked="true"]`).first().waitFor();
};
const tab = (dialog, name) => dialog.getByRole("tab", { name }).click();
const button = (dialog, name) => dialog.getByRole("button", { name, exact: true });

// Each opens a panel, does what a person would do there, and ends with something worth a look.
const TOURS = {
  evaluation: async ({ dialog, look }) => {
    await flip(dialog, "Evaluation suite");
    assert.equal(await dialog.locator("tbody tr").count(), 12);
    await look("results");
    await tab(dialog, "What is saved");
    await dialog.getByText("41% less").waitFor();
    const choices = dialog.getByRole("table", { name: "Ways to choose who answers" });
    await choices.getByText("6,264.706", { exact: true }).waitFor();
    await button(choices, "Tokens per correct answer").click();
    assert.match(await choices.locator("tbody tr").first().innerText(), /5,751\.429/);
    await look("saving");
    await tab(dialog, "Answers");
    await dialog.getByText("Read the answer").first().click();
    await tab(dialog, "New run");
    await dialog.locator("fieldset").first().getByRole("checkbox").first().check();
    // Change the plan before the demo promise settles. A late response cannot restore consent.
    await dialog.evaluate((root) => {
      [...root.querySelectorAll("button")].find((b) => b.textContent === "Show what it would send").click();
      const compare = [...root.querySelectorAll("label")].find((label) => label.textContent.includes("Also send everything")).querySelector("input");
      compare.click();
      compare.click();
    });
    await dialog.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.equal(await dialog.getByText("Send 18 requests?").count(), 0);
    await button(dialog, "Show what it would send").click();
    await dialog.getByText("Send 18 requests?").waitFor();
    await look("plan");
    // A changed plan is not the plan that was read.
    await dialog.getByRole("checkbox", { name: /Also send everything/ }).check();
    assert.equal(await dialog.getByText("Send 18 requests?").count(), 0);
    await button(dialog, "Show what it would send").click();
    await dialog.getByText("Send 36 requests?").waitFor();
    await button(dialog, "Start the run").click();
    await dialog.getByText(/The demo has no AI/).waitFor();
  },
  ratings: async ({ dialog, look }) => {
    await flip(dialog, "Private ratings");
    await button(dialog, "Not good").nth(1).click();
    await dialog.getByLabel("Reason").selectOption("wrong");
    await look("answers");
    await tab(dialog, "Compare without names");
    assert.equal(await dialog.locator(".measure-pair").getByText("Claude").count(), 0, "the names stay hidden");
    await button(dialog, "Left is better").click();
    await dialog.locator(".measure-pair").getByText("Claude").waitFor();
    await look("pair");
    await tab(dialog, "What it adds up to");
    await dialog.getByText("9 of 11 (82%)").waitFor();
  },
  routing: async ({ dialog, look }) => {
    await flip(dialog, "Route each message by results");
    await dialog.getByText("Everyone", { exact: true }).waitFor();
    await look("kinds");
    await tab(dialog, "Try a message");
    await dialog.getByRole("textbox", { name: "Message", exact: true }).fill("Fix the bug in this code");
    await button(dialog, "Count the votes").click();
    await dialog.getByText("Answers", { exact: true }).waitFor();
    await look("votes");
    await tab(dialog, "Decisions");
    const decisions = dialog.locator(".measure-list > li");
    assert.equal(await decisions.count(), 5);
    for (const reason of ["The completion check", "The local model needed help"]) {
      const decision = decisions.filter({ hasText: reason });
      assert.equal(await decision.getByRole("button", { name: "Scorecard" }).count(), 1);
    }
    assert.equal(await decisions.filter({ hasText: "tokens in 24 hours" }).getByRole("button", { name: "Scorecard" }).count(), 0);
    await look("decisions");
  },
  limits: async ({ dialog, look }) => {
    await flip(dialog, "Spending limits");
    await dialog.getByText("Sits out").waitFor();
    await dialog.getByLabel("Most tokens in 24 hours", { exact: true }).fill("a lot");
    await button(dialog, "Save limits").click();
    await dialog.getByRole("alert").waitFor();
    await dialog.getByLabel("Most tokens in 24 hours", { exact: true }).fill("3,000,000");
    await look("limits");
    await button(dialog, "Save limits").click();
    await dialog.getByText(/of 3,000,000/).waitFor();
  },
  rounds: async ({ dialog, look }) => {
    await flip(dialog, "Rounds of ideas");
    await flip(dialog, "Ways to share the work");
    await dialog.getByRole("textbox", { name: "Ideas about" }).fill("a quieter street");
    await button(dialog, "Start a round").click();
    await dialog.getByText(/Two answers from each/).waitFor();
    await dialog.getByRole("radio", { name: /Offline only/ }).click();
    await dialog.locator('input[type="radio"]:checked').waitFor();
    assert.equal(await dialog.getByRole("radio", { name: /Offline only/ }).isChecked(), true);
    await look("rounds");
  },
  mentor: async ({ dialog, look }) => {
    await flip(dialog, "Help from a mentor");
    await dialog.getByText("The answer", { exact: true }).waitFor();
    await look("mentor");
    await button(dialog, "Keep as a lesson").click();
    await dialog.getByText("Done", { exact: true }).first().waitFor();
    assert.equal(await dialog.getByRole("button", { name: "Delete" }).count(), 2);
  },
  profile: async ({ dialog, look }) => {
    await flip(dialog, "Measured record of each AI");
    await dialog.getByText(/38% of your commands failed/).waitFor();
    await look("profile");
  },
  preflight: async ({ dialog, look }) => {
    await flip(dialog, "Check a cloud AI's work");
    await dialog.getByText("AssertionError").waitFor();
    await look("preflight");
    await button(dialog, "Run them now").click();
    await button(dialog, "Run once").click();
    await dialog.getByText(/The demo runs no commands/).waitFor();
  },
};

try {
  for (const theme of ["netrunner", "glass", "retro84"]) {
    for (const [name, tour] of Object.entries(TOURS)) {
      const { page, dialog } = await open(theme, name);
      const look = async (what) => {
        assert.deepEqual(await faint(dialog), [], `${theme} ${name} ${what}: every word can be read`);
        assert.ok(await wide(dialog) <= 1, `${theme} ${name} ${what}: nothing is cut off at the side`);
        if (pictures) await page.screenshot({ path: join(pictures, `${name}-${what}-${theme}.png`) });
      };
      await tour({ page, dialog, look });
      await page.keyboard.press("Escape");
      await dialog.waitFor({ state: "detached" });
      await page.close();
    }
    // The two that share a folder with the suite are opened from the Control Room, as a person does.
    for (const [tile, act] of [["efficiency-benchmark", async (dialog) => { await dialog.getByText("masks an API key").waitFor(); }],
      ["edge-cases", async (dialog) => { await button(dialog, "Use the example").click(); await button(dialog, "Make edge cases").click(); await dialog.getByText("an apostrophe").waitFor(); }]]) {
      const page = await browser.newPage({ viewport: { width: 1280, height: 860 }, reducedMotion: "reduce" });
      page.on("pageerror", (error) => errors.push(`${theme} ${tile}: ${error.message}`));
      await page.goto(`${base}?theme=${theme}&scene=cards&step=99&room=1`);
      const at = page.locator(`[data-tile="${tile}"]`);
      await at.waitFor();
      await at.focus();
      await page.locator(".room-chosen").getByRole("button", { name: "Open", exact: true }).click();
      const dialog = page.locator(".kit-dialog").last();
      await dialog.waitFor();
      await act(dialog);
      assert.deepEqual(await faint(dialog), [], `${theme} ${tile}`);
      if (pictures) await page.screenshot({ path: join(pictures, `${tile}-${theme}.png`) });
      await page.close();
    }
  }
  // A narrow window: nothing but a table scrolls sideways.
  for (const name of Object.keys(TOURS)) {
    const { page, dialog } = await open("netrunner", name, { width: 430, height: 800 });
    assert.ok(await wide(dialog) <= 1, `${name} fits a narrow window`);
    if (pictures) await page.screenshot({ path: join(pictures, `${name}-narrow.png`) });
    await page.close();
  }
  // Their buttons in the main window are there only while the feature is on, and open the panel.
  for (const [query, flag, name, title] of [["ratings", "Private ratings", "Rate", "Private ratings"], ["rounds", "Ways to share the work", "Rounds", "Ideas and ways to share the work"],
    ["routing", "Route each message by results", "Routing on", "Route each message by results"]]) {
    const { page, dialog } = await open("netrunner", query, { width: 1500, height: 900 });
    const main = page.locator(".topbar-status, .composer, main").getByRole("button", { name, exact: true, includeHidden: true });
    assert.equal(await main.count(), 0, `${name} is hidden while it is off`);
    await flip(dialog, flag);
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
    // Another chat's decision is not shown in this one.
    await page.evaluate(() => window.__consiliumSignal("decisions/added", { what: "routing", conversation: "other", agents: ["claude"], why: "", ballot: { decided: true } }));
    await main.first().click();
    await page.getByRole("dialog", { name: title }).waitFor();
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
    if (pictures) await page.screenshot({ path: join(pictures, `main-${query}.png`) });
    await page.close();
  }
  assert.deepEqual(errors, []);
  console.log("The measuring panels work and can be read in all three themes.");
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
