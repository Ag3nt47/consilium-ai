// Exercise the real desktop layout in the browser demo without running a command or loading a link.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-narrow-"));
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false } });
let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ viewport: { width: 1280, height: 960 }, reducedMotion: "reduce" });
  page.setDefaultTimeout(120_000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  const ticks = String.fromCharCode(96).repeat(3);
  const link = { version: 1, title: "Trailhead trail maps and release notes", format: "link", content: "https://example.org/maps" };
  const text = [ticks + (process.platform === "win32" ? "powershell" : "bash"), "git status", ticks, "", ticks + "material", JSON.stringify(link), ticks].join("\n");
  await page.addInitScript(text => {
    window.__consiliumDemoScene = { title: "Narrow controls", script: [
      { sender: "human", minutes: 0, text: "Show the project and map." },
      { sender: "claude", minutes: 1, text },
    ] };
  }, text);
  await page.goto("http://127.0.0.1:" + server.httpServer.address().port + "/?scene=script&step=99&theme=netrunner", { waitUntil: "commit" });
  await page.locator(".material-actions").first().waitFor();
  await page.locator(".command-actions .autorun-chat").first().waitFor();
  await page.locator(".workspace-toggle").first().evaluate(node => { if (node.getAttribute("aria-pressed") !== "true") node.click(); });
  const splitter = page.locator(".project-workspace-splitter");
  await splitter.waitFor();
  for (const percent of [38, 28]) {
    await splitter.evaluate((bar, width) => {
      const steps = (Number(bar.getAttribute("aria-valuenow")) - width) / 2;
      for (let i = 0; i < Math.abs(steps); i++) bar.dispatchEvent(new KeyboardEvent("keydown", {key: steps > 0 ? "ArrowLeft" : "ArrowRight", bubbles: true}));
    }, percent);
    await page.waitForFunction(value => document.querySelector(".project-workspace-splitter")?.getAttribute("aria-valuenow") === String(value), percent);
    for (const width of [1280, 1100, 960, 850, 760]) {
      await page.setViewportSize({ width, height: 960 });
      const results = await page.evaluate(async () => {
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        const column = document.querySelector(".chat-column").getBoundingClientRect();
        const rows = document.querySelectorAll(".chat-column .command-actions, .chat-column .material-actions");
        return [...rows].map(row => {
          const card = row.closest(".command-box, .material-card").getBoundingClientRect();
          const buttons = [...row.querySelectorAll("button")];
          const clipped = buttons.filter(button => {
            const box = button.getBoundingClientRect();
            return box.width < 1 || box.height < 1 || button.scrollWidth > button.clientWidth + 1
              || button.scrollHeight > button.clientHeight + 1 || box.left < Math.max(card.left, column.left) - 1
              || box.right > Math.min(card.right, column.right) + 1 || box.top < card.top - 1 || box.bottom > card.bottom + 1;
          });
          return { name: row.className, count: buttons.length, clipped: clipped.map(button => button.innerText) };
        });
      });
      assert.ok(results.some(row => row.name === "command-actions" && row.count >= 4));
      assert.ok(results.some(row => row.name === "material-actions" && row.count === 6));
      for (const row of results) assert.deepEqual(row.clipped, [], `${row.name} at ${width}px with ${percent}% chat`);
    }
  }
  assert.deepEqual(errors, []);
  console.log("All command and material controls fit at five window widths and two workspace splits.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
