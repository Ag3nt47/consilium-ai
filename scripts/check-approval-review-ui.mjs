// Run with Playwright and Chromium installed. Only the browser fixture handles decisions.
//   node scripts/check-approval-review-ui.mjs
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-review-"));
const server = await createServer({
  cacheDir, optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "approval-review-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { ApprovalInbox } from "./ApprovalInbox";
        import { NightShiftPanel } from "./NightShift";
        import { api } from "./api";
        import "./styles.css";
        const root = createRoot(document.getElementById("root"));
        window.fixture = { api, inbox: props => root.render(<ApprovalInbox {...props} />),
          night: props => root.render(<NightShiftPanel {...props} />) };
      `;
    },
  }],
});
let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ viewport: { width: 980, height: 760 }, reducedMotion: "reduce" });
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`, { waitUntil: "commit" });
  await page.waitForFunction(() => window.fixture, null, { timeout: 120_000 });
  await page.evaluate(() => {
    const { api } = window.fixture;
    window.calls = [];
    window.command = {
      kind: "command", event: "source", index: 2, ts: Date.now(), sender: "Alice",
      label: "bash", text: "git status\ngit diff", risk: "Example risk", linked: false,
    };
    window.inbox = { groups: [{ conversation: "site", title: "Company site", items: [command], auto_run: false }], total: 1, unread: 0 };
    window.job = {
      id: "work", title: "Add instant search", state: "ready", project: "/work", commit: "abcd0123456789",
      base: "base", files: 1, checks: "Tests passed", source: "you", review: { by: "Other", passed: true, said: "Success" },
    };
    window.view = { settings: { commands: true, on: false }, running: false, project: "/work", jobs: [job], lessons: [], overlaps: {} };
    window.patch = { patch: "diff --git a/site.js b/site.js\n--- a/site.js\n+++ b/site.js\n@@ -1 +1 @@\n-const search = false;\n+const search = true;", cut: false };
    Object.assign(api, {
      waitingApprovals: async () => structuredClone(inbox),
      nightShift: async () => structuredClone(view),
      nightChanges: async () => structuredClone(patch),
      nightJob: async (id, action) => calls.push([id, action]),
    });
    const common = { agents: [], failed: "", onRefresh: async () => {}, onClose: () => calls.push(["closed"]) };
    window.commands = () => fixture.inbox({ ...common, waiting: structuredClone(inbox),
      onDecide: async (conversation, item, approved) => calls.push([conversation, item.event, item.index, approved]) });
    window.diffs = () => fixture.night({ ...common, conversation: null, workspace: null, view: structuredClone(view) });
    commands();
  });
  const button = (name) => page.getByRole("button", { name, exact: true }).first();
  const click = (name) => button(name).click();
  const visible = (text) => page.getByText(text, { exact: false }).first().waitFor({ state: "visible" });
  const calls = () => page.evaluate(() => window.calls);

  await click("Review command");
  await visible("Run once");
  await page.keyboard.press("Escape");
  await click("Review command");
  await page.evaluate(() => { command.text = "git diff"; });
  await click("Run once");
  await visible("This item changed");
  assert.deepEqual(await calls(), []);
  await click("Back");
  await page.evaluate(() => commands());
  for (const answer of ["Run once", "Deny"]) {
    await click("Review command");
    await click(answer);
    await button("Review command").waitFor({ state: "visible" });
  }
  assert.deepEqual(await calls(), [["site", "source", 2, true], ["site", "source", 2, false]]);

  // Leaving while verification is in flight must invalidate its callback.
  await click("Review command");
  await page.evaluate(() => {
    fixture.api.waitingApprovals = async () => new Promise((resolve) => { window.resume = () => resolve(inbox); });
  });
  await click("Run once");
  await visible("Checking for changes");
  await click("Back");
  await page.evaluate(() => { resume(); diffs(); });

  await click("Review & merge");
  await visible("Merge reviewed changes");
  await click("Show Git patch");
  await page.evaluate(() => { patch.patch += " "; });
  await click("Merge reviewed changes");
  await visible("This item changed");
  await click("Back");
  assert.equal((await calls()).length, 2);
  await click("Review & merge");
  await click("Merge reviewed changes");
  await button("Review & merge").waitFor({ state: "visible" });
  assert.deepEqual((await calls()).at(-1), ["work", "merge"]);
  await page.evaluate(() => { patch.cut = true; });
  await click("Review & merge");
  await visible("A full text diff is unavailable");
  assert.equal(await button("Merge reviewed changes").count(), 0);
  await click("Back");
  await page.evaluate(() => { patch.cut = false; });
  await click("Review & merge");
  await visible("Merge reviewed changes");
  await page.evaluate(() => { job.state = "merged"; diffs(); });
  await visible("This item changed");
  assert.ok(await button("Merge reviewed changes").isDisabled());
  assert.deepEqual(errors, []);
  console.log("Command and diff review controls passed.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
