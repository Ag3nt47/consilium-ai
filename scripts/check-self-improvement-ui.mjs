// Opens the panels of the self-improvement features in a real browser, in all three themes, wide
// and narrow, on the browser demo: no engine, app data or account is touched.
//   node scripts/check-self-improvement-ui.mjs [--port 1449] [--shots <folder>]
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const option = (name) => { const at = process.argv.indexOf(name); return at < 0 ? null : process.argv[at + 1]; };
const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-self-"));
const shots = option("--shots");
if (shots) await mkdir(shots, { recursive: true });
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: Number(option("--port") ?? 0), strictPort: false, hmr: false } });
await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });

/** Each panel: its address, what it must show at once, and what to do in it. */
const PANELS = [
  {
    param: "evolve", shows: ["Resize an image in less time", "36.4% better", "#1 and #3 together"],
    steps: [
      ["changes", async (panel) => { await panel.getByRole("button", { name: "See the changes" }).click(); await panel.getByText("src/resize.ts").first().waitFor(); }],
      ["new", async (panel) => {
        await panel.getByRole("tab", { name: "New run" }).click();
        await panel.getByRole("button", { name: "Ask to start" }).click();
        await panel.getByText("Say what should get better.").waitFor();
        await panel.getByLabel("What should get better").fill("Faster");
        await panel.getByLabel("A file of the project").fill("src/none.ts");
        await panel.getByRole("button", { name: "Add" }).click();
        await panel.getByText("is not one of the project's committed files").waitFor();
        await panel.getByLabel("A file of the project").fill("src/resize.ts");
        await panel.getByRole("button", { name: "Add" }).click();
        await panel.getByLabel("Command that measures it").fill("node bench/resize.mjs");
        await panel.getByRole("button", { name: "Ask to start" }).click();
        await panel.getByText("The demo runs nothing").waitFor();
      }],
    ],
  },
  {
    param: "proposals", shows: ["Do not wait after the last failed upload", "Released", "Try 1"],
    steps: [["new", async (panel) => {
      await panel.getByRole("tab", { name: "New proposal" }).click();
      await panel.getByText("test (windows-latest)").waitFor();
      await panel.getByRole("button", { name: "Ask to start" }).click();
      await panel.getByText("The demo asks no AI").waitFor();
    }]],
  },
  { param: "upkeep", shows: ["Where each job stands", "Find out why", "src/server.ts"], steps: [["on", async (panel) => { await panel.getByText("310,000 of 2,000,000").waitFor(); }]] },
  {
    param: "steptimes", shows: ["git_changes_view", "Longest wait"],
    steps: [["cleared", async (panel) => { await panel.getByRole("button", { name: "Begin anew" }).click(); await panel.getByRole("button", { name: "Begin anew" }).first().click(); await panel.getByText("Nothing was counted yet").waitFor(); }]],
  },
  {
    param: "clearup", shows: ["Your folders, your other branches"],
    steps: [["asked", async (panel) => {
      for (const text of ["Everything in it is on a branch", "It holds changes that were never committed."]) await panel.getByText(text).waitFor();
      const pick = panel.getByRole("checkbox").first();
      const remove = panel.getByRole("button", { name: "Delete the chosen" });
      await pick.check();
      await panel.getByText(/1 selected.*412 MB/).waitFor();
      await panel.getByRole("button", { name: "Look again" }).click();
      await panel.getByText(/1 selected/).waitFor({ state: "hidden" });
      assert.equal(await pick.isChecked(), false);
      assert.equal(await remove.isDisabled(), true);
      await pick.check();
      await remove.click();
      await panel.getByText("Nothing is deleted before you approve it.").waitFor();
    }]],
  },
  {
    param: "handoffs", shows: ["Hand over unfinished work", "Met", "Points met"],
    steps: [["earlier", async (panel) => { await panel.getByRole("table").getByRole("button").last().click(); await panel.getByText("At most 170 words").waitFor(); }], ["asked", async (panel) => { await panel.getByRole("button", { name: "Ask four questions" }).click(); await panel.getByText("Nothing is asked before you approve it.").waitFor(); }]],
  },
  {
    param: "releasetimes", shows: ["Updates of this computer", "1.4.1", "Not loaded"],
    steps: [["github", async (panel) => { await panel.getByRole("button", { name: "Read them now" }).click(); await panel.getByText("macOS was built last in each of 2 whole runs").waitFor();
      await panel.getByText("Intel verification finished 3 min after the last build").waitFor();
      await panel.getByText("Apple silicon check", { exact: true }).first().waitFor(); }]],
  },
];

/** Words too faint on what is behind them, by the browser's own computed colours. */
const faint = (panel) => panel.evaluate((top) => {
  const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const rgba = (colour) => { canvas.clearRect(0, 0, 1, 1); canvas.fillStyle = colour; canvas.fillRect(0, 0, 1, 1); const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data; return [r, g, b, a / 255]; };
  const over = (front, back) => [0, 1, 2].map((i) => front[i] * front[3] + back[i] * (1 - front[3])).concat(1);
  const light = (c) => { const [r, g, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const out = [];
  for (const element of top.querySelectorAll("*")) {
    if (![...element.childNodes].some((node) => node.nodeType === 3 && node.textContent.trim()) || !element.getClientRects().length || element.closest(":disabled, .btn.primary, svg, option, select")) continue;
    const behind = [];
    for (let up = element; up; up = up.parentElement) behind.unshift(rgba(getComputedStyle(up).backgroundColor));
    const back = behind.reduce((under, colour) => over(colour, under), [10, 10, 14, 1]);
    const [low, high] = [light(over(rgba(getComputedStyle(element).color), back)), light(back)].sort((a, b) => a - b), ratio = (high + 0.05) / (low + 0.05);
    if (ratio < 4.5) out.push(`${element.className || element.tagName}: “${element.textContent.trim().slice(0, 30)}” ${ratio.toFixed(2)}`);
  }
  return out;
});
/** Whatever sticks out of the panel sideways without a scroll bar of its own. */
const wide = (panel) => panel.evaluate((top) => [...top.querySelectorAll("*")].filter((element) => {
  const box = element.getBoundingClientRect(), edge = top.getBoundingClientRect();
  if (!box.width || box.right <= edge.right + 1) return false;
  for (let up = element.parentElement; up && up !== top; up = up.parentElement) if (/auto|scroll|hidden/.test(getComputedStyle(up).overflowX) && !up.matches(".kit-dialog-body")) return false;
  return true;
}).map((element) => element.className || element.tagName));

/** Turns the panel's own switch on, through the second question where there is one. */
async function turnOn(panel) {
  const own = panel.getByRole("switch").first();
  assert.equal(await own.getAttribute("aria-checked") ?? String(await own.isChecked()), "false", "every feature starts off");
  await own.click();
  const sure = panel.getByRole("button", { name: /^Turn (it )?on/ });
  if (await sure.count()) await sure.first().click();
  await panel.locator('[role="switch"][aria-checked="true"], input[role="switch"]:checked').first().waitFor();
}

const errors = [];
try {
  const only = option("--only");
  for (const { param, shows, steps = [] } of PANELS.filter((panel) => !only || panel.param === only)) for (const theme of ["netrunner", "glass", "retro84"]) for (const size of [{ width: 1440, height: 900 }, { width: 560, height: 860 }]) {
    const page = await browser.newPage({ viewport: size, reducedMotion: "reduce" }), where = `${param} ${theme} ${size.width}`;
    page.on("pageerror", (error) => errors.push(`${where}: ${error.message}`));
    page.on("console", (message) => { if (message.type() === "error" && !/Failed to load resource/.test(message.text())) errors.push(`${where}: ${message.text()}`); });
    await page.goto(`${base}?theme=${theme}&scene=cards&step=99&${param}=1`);
    const panel = page.locator(".kit-dialog");
    const look = async (step) => {
      if (shots) await page.screenshot({ path: join(shots, `${param}-${step}-${theme}-${size.width}.png`) });
      assert.deepEqual(await faint(panel), [], `${where}: every word can be read`);
      assert.deepEqual(await wide(panel), [], `${where}: nothing is cut off at the side`);
    };
    for (const text of shows) await panel.getByText(text).first().waitFor();
    await look("open");
    await turnOn(panel);
    for (const [step, act] of steps) { await act(panel, page); await look(step); }
    await page.keyboard.press("Escape");
    await panel.waitFor({ state: "detached" });
    await page.close();
  }
  assert.deepEqual(errors, []);
  console.log("The panels open, answer and can be read in every theme, wide and narrow.");
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
