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
    window.commands = (failed = "") => fixture.inbox({ ...common, failed, waiting: structuredClone(inbox),
      onShow: (conversation, event) => calls.push(["show", conversation, event]),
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
  // The inbox can navigate to an MCP call or review it here, without granting the server anything.
  await page.evaluate(() => {
    window.calls = [];
    window.tool = {
      ...command, kind: "tool", event: "map-query", index: 3, label: "aurelia / gods_eye_view",
      text: JSON.stringify({ query: "Find the station" }, null, 2), risk: null,
    };
    window.inbox = { groups: [{ conversation: "travel", title: "Travel", items: [tool], auto_run: false }], total: 1, unread: 0 };
    fixture.api.waitingApprovals = async () => structuredClone(inbox);
    commands();
  });
  await click("Review tool call");
  const review = page.getByRole("dialog", { name: "Review tool call" });
  await review.getByText(/sends this query to Aurelia/).waitFor();
  assert.equal(await review.getByLabel("Tool arguments").textContent(), await page.evaluate(() => tool.text));
  await review.getByRole("button", { name: "Show in chat" }).click();
  assert.deepEqual(await calls(), [["show", "travel", "map-query"]]);

  await click("Review tool call");
  await page.evaluate(() => { tool.text = JSON.stringify({ query: "Different query" }); });
  await click("Run once");
  await visible("This item changed");
  assert.ok(await button("Deny").isDisabled());
  await click("Back");
  await page.evaluate(() => commands());
  await click("Review tool call");
  await page.evaluate(() => commands("Offline"));
  await visible("This item changed");
  await page.evaluate(() => commands());
  assert.ok(await button("Run once").isDisabled(), "a failed refresh invalidates the open review");
  await click("Back");
  assert.deepEqual(await calls(), [["show", "travel", "map-query"]]);
  for (const answer of ["Run once", "Deny"]) {
    await click("Review tool call");
    await click(answer);
    await review.waitFor({ state: "detached" });
  }
  assert.deepEqual(await calls(), [["show", "travel", "map-query"], ["travel", "map-query", 3, true], ["travel", "map-query", 3, false]]);
  await click("Review tool call");
  await page.evaluate(() => { inbox.groups = []; inbox.total = 0; commands(); });
  await visible("This item changed");
  assert.ok(await button("Run once").isDisabled());
  assert.ok(await button("Deny").isDisabled());
  assert.deepEqual(errors, []);
  console.log("Command, tool call and diff review controls passed.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
