// Run with Playwright and Chromium installed. The fixture intercepts every worker command.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-worker-start-"));
const server = await createServer({
  cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, hmr: false },
  optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  plugins: [{
    name: "worker-start-fixture", enforce: "pre",
    transform(_, id) {
      const file = id.replaceAll("\\", "/");
      if (file.endsWith("/src/features/capabilities.ts")) return "export const useCapability = () => ({ on: true });";
      if (file.endsWith("/src/features/backend.ts")) return `
        export const sentence = String;
        export const useEngine = () => ({ data: window.view, refresh: async () => {} });
        export const command = name => async ({ job }) => {
          if (name !== "workers_start") throw Error(name);
          if (window.hold) await new Promise((_, reject) => { window.refuse = () => reject(Error("Start refused")); });
          window.starts.push(job);
          return "fixture";
        };
      `;
      if (file.endsWith("/src/main.tsx")) return `
        import { createRoot } from "react-dom/client";
        import { WorkersPanel } from "./features/workers/WorkersPanel";
        const root = createRoot(document.getElementById("root"));
        window.starts = [];
        window.view = { jobs: [], workers: ["One", "Two", "Reader"].map(id =>
          ({ id, name: id, may_read: true, may_edit: id !== "Reader" })) };
        window.show = (workspace = "first") => root.render(
          <WorkersPanel ctx={{ conversation: "chat", workspace, agents: [] }} onClose={() => {}} />
        );
        window.show();
      `;
    },
  }],
});
let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`);
  const form = page.locator(".workers-form");
  const agent = form.getByRole("combobox"), steps = form.locator("textarea");
  const edit = form.getByLabel(/may edit files/), restart = form.getByLabel(/after Consilium restarts/);
  const start = form.getByRole("button", { name: "Start the job" });
  const options = () => Promise.all([edit.isChecked(), restart.isChecked()]);
  await steps.fill("Check the example");
  await page.evaluate(() => { window.view.workers.reverse(); window.show(); });
  await page.waitForFunction(() => document.querySelector(".workers-form select option").value === "Reader");
  assert.equal(await agent.inputValue(), "One", "reordering cannot replace the initial worker");
  await page.evaluate(() => { window.view.workers.reverse(); window.show(); });
  await edit.check();
  await restart.check();
  await agent.selectOption("Two");
  assert.deepEqual(await options(), [false, false], "a different editor needs fresh choices");
  await edit.check();
  await agent.selectOption("Reader");
  assert.ok(await edit.isDisabled());
  await agent.selectOption("Two");
  assert.equal(await edit.isChecked(), false, "a hidden selection cannot return");
  await edit.check();
  await restart.check();
  await page.evaluate(() => {
    window.view.workers[1] = { ...window.view.workers[1], name: "Renamed" };
    window.show();
  });
  await page.waitForFunction(() => document.querySelector(".workers-form select").selectedOptions[0].text === "Renamed");
  assert.deepEqual(await options(), [true, true], "refreshing the same worker keeps both choices");
  await page.evaluate(() => { window.view.workers[1].may_edit = false; window.show(); });
  await page.waitForFunction(() => document.querySelector(".workers-form input[type=checkbox]").disabled);
  assert.deepEqual(await options(), [false, false], "a permission change clears the choices");
  await page.evaluate(() => { window.view.workers[1].may_edit = true; window.show(); });
  await edit.check();
  await restart.check();
  await page.evaluate(() => window.show("second"));
  await page.waitForFunction(() => !document.querySelector(".workers-form input[type=checkbox]:checked"));
  assert.equal(await steps.inputValue(), "Check the example");

  await edit.check();
  await restart.check();
  await page.evaluate(() => {
    window.removed = window.view.workers.splice(1, 1)[0];
    window.show("second");
  });
  await form.getByRole("status").waitFor();
  assert.equal(await agent.inputValue(), "", "a removed worker needs a new choice");
  assert.equal(await steps.inputValue(), "Check the example");
  assert.deepEqual(await options(), [false, false]);
  for (const control of [edit, restart, start]) assert.ok(await control.isDisabled());
  await form.evaluate((element) => element.requestSubmit());
  await page.evaluate(() => { window.view.workers.push(window.removed); window.show("second"); });
  await page.waitForFunction(() => document.querySelector('.workers-form select option[value="Two"]'));
  assert.equal(await agent.inputValue(), "", "returning workers cannot pick up an abandoned selection");
  assert.equal(await page.evaluate(() => window.starts.length), 0);
  await agent.selectOption("Two");
  assert.deepEqual(await options(), [false, false], "selecting again requires fresh choices");
  await edit.check();
  await restart.check();
  await page.evaluate(() => { window.hold = true; });
  await start.click();
  await page.waitForFunction(() => Boolean(window.refuse));
  for (const control of [agent, steps, edit, restart, start]) assert.ok(await control.isDisabled());
  await page.evaluate(() => window.refuse());
  await form.getByText("Error: Start refused").waitFor();
  assert.deepEqual(await options(), [true, true], "a refused start keeps the same draft");
  await page.evaluate(() => { window.hold = false; });
  await start.click();
  await page.waitForFunction(() => window.starts.length === 1);
  assert.deepEqual(await options(), [false, false], "the next job starts with both options off");
  await steps.fill("Check another example");
  await start.click();
  assert.deepEqual(await page.evaluate(() => window.starts.map(job => [job.agent, job.edit, job.after_restart])),
    [["Two", true, true], ["Two", false, false]]);
  assert.deepEqual(errors, []);
  console.log("Worker start options passed.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
