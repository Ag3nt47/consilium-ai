// Run with node scripts/check-github-updates-ui.mjs and the project's Playwright setup.
// Use the real panel with fixture data. No Tauri session, account or installer is involved.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-update-ui-"));
const server = await createServer({
  cacheDir, logLevel: "error",
  server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "github-updates-fixture",
    enforce: "pre",
    load(id) {
      const path = id.replaceAll("\\", "/");
      if (path.endsWith("/src/main.tsx")) return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { GitHubUpdates } from "./features/github-updates/GitHubUpdates";
        import "./features/github-updates/github-updates.css";
        createRoot(document.getElementById("root")).render(<GitHubUpdates />);
      `;
      if (path.endsWith("/src/features/github-updates/api.ts")) return `
        export const readUpdates = async () => window.sample;
        export const decideUpdate = async (choice) => {
          window.decisions.push(choice);
          return window.sample;
        };
        export const checkUpdates = readUpdates, enableUpdates = readUpdates, linkSource = readUpdates;
      `;
    },
  }],
});

let browser;
try {
  await server.listen();
  browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 460, height: 800 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript(() => {
    const common = { repo: "owner/repository", latest: "v2.0.0", installed: "1.0.0", previous: 0, state: "review" };
    window.decisions = [];
    window.sample = { enabled: true, checking: false, checked: 0, items: [
      { ...common, kind: "skill", id: "skill:test", name: "Test skill", path: "SKILL.md", token: "skill-one",
        before: "Old instructions", after: "New instructions", previous: 1 },
      { ...common, kind: "tool", id: "tool:example", name: "Unsigned", token: "file-one" },
      { ...common, kind: "tool", id: "tool:archive", name: "Archive", token: "archive-one", reveal_only: true },
      { kind: "module", id: "status:modules", name: "Installed modules", state: "error",
        message: "Module updates stopped. Cannot read publisher list." },
      { ...common, kind: "module", id: "module:notes", name: "Notes", state: "unlinked", repo: "" },
      { ...common, kind: "project", id: "project:guide", name: "Guide", path: "guide.zip",
        state: "error", message: "Offline", location: "github-updates/example/guide.zip" },
      { ...common, kind: "project", id: "project:demo", name: "Delayed", state: "waiting",
        wait_version: "v2.0.0", wait_until: 1900000000, replaced: true },
    ] };
  });
  // A fresh Vite cache can take over 30 seconds on a busy build host.
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`, { timeout: 90_000 });
  const row = (name) => page.getByRole("article", { name, exact: true });
  const click = (item, name) => row(item).getByRole("button", { name, exact: true }).click();
  await row("Delayed").getByText(/72-hour wait restarted/).waitFor();
  assert.equal(await row("Delayed").getByRole("button").count(), 0);
  await row("Installed modules").getByText(/Module updates stopped/).waitFor();
  assert.equal(await row("Installed modules").getByRole("button").count(), 0);
  await row("Notes").getByRole("button", { name: "Link GitHub source" }).waitFor();
  await row("Guide").getByText("github-updates/example/guide.zip").waitFor();
  await row("Guide").getByRole("button", { name: "Unlink" }).waitFor();
  await click("Test skill", "Review update");
  await row("Test skill").locator("td.sbs-gone").filter({ hasText: "Old instructions" }).waitFor();
  await row("Test skill").locator("td.sbs-come").filter({ hasText: "New instructions" }).waitFor();
  assert.deepEqual(await page.evaluate(() => window.decisions), []);
  await click("Test skill", "Approve once");
  await click("Test skill", "Restore version 1");
  await click("Test skill", "Restore");
  await click("Unsigned", "Review update");
  await click("Unsigned", "Skip this update");
  await click("Archive", "Review update");
  await click("Archive", "Show download");
  assert.deepEqual(await page.evaluate(() => window.decisions), [
    { id: "skill:test", action: "approve", token: "skill-one", previous: 0 },
    { id: "skill:test", action: "restore", token: "skill-one", previous: 1 },
    { id: "tool:example", action: "skip", token: "file-one", previous: 0 },
    { id: "tool:archive", action: "approve", token: "archive-one", previous: 0 },
  ]);
  assert.deepEqual(errors, []);
  console.log("GitHub updates panel passed review, restore, skip, archive, hold, module error and saved location checks.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
