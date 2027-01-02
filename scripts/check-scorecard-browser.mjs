// Render the real panel with controlled service replies. Keep the clipboard in this page.
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { createServer } from "vite";

const { webkit } = process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? await import(pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href)
  : await import("playwright");
const server = await createServer({
  logLevel: "error", server: { host: "127.0.0.1", port: 0, hmr: false },
  plugins: [{
    name: "scorecard-fixture", enforce: "pre",
    transform(_, id) {
      const file = id.replaceAll("\\", "/");
      if (file.endsWith("/src/features/capabilities.ts")) return "export const useCapability = () => ({ known: false });";
      if (file.endsWith("/src/api.ts")) return "export const api = {};";
      if (file.endsWith("/src/main.tsx")) return `
        import { createRoot } from "react-dom/client";
        import { Scorecard } from "./Scorecard";
        import { api } from "./api";
        const root = createRoot(document.getElementById("root"));
        const agents = [{ id: "gpt", name: "Reader" }];
        window.copies = [];
        Object.defineProperty(navigator, "clipboard", {
          value: { writeText: async text => window.copies.push(text) }
        });
        window.reads = [];
        api.scorecard = (project, from) => new Promise((resolve, reject) => window.reads.push({
          project, from, reject,
          answer(n) {
            const here = [{ agent: "gpt", answered: n, tasks_taken: n, tasks_finished: n }];
            resolve({ project, from, to: Date.now(), here, overall: here, cloud_turn_log: true,
              local_work_log: true, read: { conversations: 1, cloud_turns: 0, local_turns: 0, took_ms: 1 } });
          }
        }));
        api.setCloudTurnLog = () => new Promise(resolve => { window.saved = resolve; });
        window.show = conversation => root.render(
          <Scorecard conversation={conversation} members={agents} agents={agents} onClose={() => {}} />
        );
        window.show("Alpha");
      `;
    },
  }],
});
let browser;
try {
  await server.listen();
  browser = await webkit.launch();
  const page = await browser.newPage();
  await page.clock.setFixedTime(new Date("2026-12-18T12:00:00Z"));
  const errors = [];
  page.on("pageerror", error => errors.push(String(error)));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`);
  const picker = page.getByRole("combobox", { name: "Window" });
  const copy = page.getByRole("button", { name: "Copy summary" });
  const waitForRead = index => page.waitForFunction(i => !!window.reads?.[i], index);
  const answer = async (i, n) => {
    await waitForRead(i);
    await page.evaluate(([index, count]) => window.reads[index].answer(count), [i, n]);
    await page.getByText(n + " answered", { exact: true }).waitFor();
  };
  const unavailable = async () => {
    assert.equal(await page.getByRole("table").count(), 0);
    assert.equal(await copy.isDisabled(), true);
    await copy.evaluate(button => button.click()); // Also check the aria-disabled handler.
    assert.deepEqual(await page.evaluate(() => window.copies), []);
  };
  await answer(0, 7);
  await picker.selectOption("today");
  await waitForRead(1);
  await unavailable();
  await page.evaluate(() => window.reads[1].reject(Error("Synthetic failure")));
  await page.getByRole("alert").filter({ hasText: "Synthetic failure" }).waitFor();
  await unavailable();
  await page.getByRole("button", { name: "Refresh" }).click();
  await answer(2, 2);
  await copy.click();
  const [summary] = await page.evaluate(() => window.copies);
  assert.match(summary, /2 answered/);
  assert.match(summary, /today/);
  assert.doesNotMatch(summary, /7 answered/);

  // A late success from the previous chat and a delayed save must both respect the new chat.
  await page.getByRole("checkbox", { name: /Time cloud/ }).click();
  await picker.selectOption("30d");
  await waitForRead(3);
  await page.evaluate(() => window.show("Beta"));
  await answer(4, 30);
  await page.evaluate(() => window.saved());
  await waitForRead(5);
  assert.deepEqual(await page.evaluate(() => [window.reads[5].project,
    window.reads[5].from === window.reads[4].from]), ["Beta", true]);
  await answer(5, 31);
  await page.evaluate(() => {
    window.reads[3].answer(99);
    return new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  });
  await copy.click();
  const latest = await page.evaluate(() => window.copies.at(-1));
  assert.match(latest, /In Beta over the last 30 days, Reader finished 31 of the 31 tasks/);
  assert.doesNotMatch(latest, /Alpha|99 answered/);
  assert.deepEqual(errors, []);
  console.log("Scorecard WebKit passed pending, failed, retried and superseded reads and a delayed timing save.");
} finally {
  await browser?.close();
  await server.close();
}
