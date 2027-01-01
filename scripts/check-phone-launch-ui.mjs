// Test the native dialog and shared signal listener with Tauri's in-memory IPC mock.
// The fixture records explicit decisions. It cannot start an app or contact a phone.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-phone-"));
const server = await createServer({
  cacheDir, optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "phone-launch-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
        import { emit } from "@tauri-apps/api/event";
        import "./styles.css";
        mockWindows("main");
        window.calls = [];
        window.request = { id: "one", target: "terminal", expires_ms: Date.now() + 300_000 };
        window.changed = () => emit("consilium://signal", { topic: "phone-launch-changed", payload: null });
        mockIPC(async (command, args) => {
          if (command === "phone_launch_pending") {
            if (window.readError) throw Error("Test read failed");
            return structuredClone(window.request);
          }
          if (command === "phone_launch_decide") {
            window.calls.push(args);
            if (window.hold) await new Promise(resolve => { window.resume = resolve; });
            if (window.decisionError) throw Error("Test launch failed");
            return "Decision recorded";
          }
          throw Error("Unexpected command " + command);
        }, { shouldMockEvents: true });
        const { PhoneLaunch } = await import("./PhoneLaunch");
        createRoot(document.getElementById("root")).render(<React.StrictMode><PhoneLaunch /></React.StrictMode>);
      `;
    },
  }],
});
let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ viewport: { width: 420, height: 760 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  page.setDefaultTimeout(90_000);
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`, { waitUntil: "commit" });
  const dialog = page.getByRole("dialog");
  const button = (name) => page.getByRole("button", { name, exact: true });
  const calls = () => page.evaluate(() => window.calls);
  await dialog.getByText(/Open a terminal/).waitFor();
  await page.keyboard.press("Enter");
  assert.deepEqual(await calls(), []);
  await button("Approve").focus();
  await page.keyboard.press("Enter");
  assert.deepEqual(await calls(), []);
  // Replace the request without signalling. The final native read still catches it.
  await page.evaluate(() => { request = { ...request, id: "two", target: "vscode" }; });
  await button("Approve").click();
  await dialog.getByText(/Visual Studio Code/).waitFor();
  assert.deepEqual(await calls(), []);
  await page.evaluate(() => { window.hold = true; });
  await button("Approve").click();
  await page.waitForFunction(() => window.resume);
  assert.ok(await button("Approve").isDisabled());
  assert.ok(await button("Dismiss").isDisabled());
  await page.keyboard.press("Escape");
  await page.evaluate(() => { window.hold = false; resume(); });
  await dialog.waitFor({ state: "detached" });
  await page.evaluate(() => changed());
  assert.deepEqual(await calls(), [{ id: "two", approve: true }]);
  await page.evaluate(() => { request = { ...request, id: "three", target: "dashboard" }; return changed(); });
  await dialog.getByText(/Consilium window to the front/).waitFor();
  await button("Dismiss").click();
  await dialog.waitFor({ state: "detached" });
  assert.deepEqual(await calls(), [{ id: "two", approve: true }, { id: "three", approve: false }]);
  await page.evaluate(() => { window.readError = true; return changed(); });
  await button("Retry").waitFor();
  assert.equal(await button("Approve").count(), 0);
  await page.evaluate(() => { window.readError = false; request = { ...request, id: "four", expires_ms: Date.now() + 5000 }; });
  await button("Retry").click();
  await dialog.waitFor();
  await dialog.waitFor({ state: "detached" });
  assert.equal((await calls()).length, 2, "expiry sends no decision");
  await page.evaluate(() => {
    window.decisionError = true;
    request = { id: "five", target: "terminal", expires_ms: Date.now() + 120_000 };
    return changed();
  });
  await button("Approve").click();
  await dialog.getByText(/Test launch failed/).waitFor();
  assert.equal((await calls()).length, 3, "a native failure must not retry the action");
  await page.evaluate(() => { window.decisionError = false; return changed(); });
  await button("Dismiss").click();
  await dialog.waitFor({ state: "detached" });
  assert.deepEqual((await calls()).slice(2), [{ id: "five", approve: true }, { id: "five", approve: false }]);
  assert.deepEqual(errors, []);
  console.log("Desktop phone launch review checks passed.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
