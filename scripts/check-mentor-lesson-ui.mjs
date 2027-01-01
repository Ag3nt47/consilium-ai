// Run with Playwright and Chromium installed. Use the real panel and signal subscription, with no mentor or app data.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-mentor-"));
const server = await createServer({
  cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, hmr: false },
  optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  plugins: [{
    name: "mentor-lesson-fixture", enforce: "pre",
    transform(_, id) {
      const file = id.replaceAll("\\", "/");
      if (file.endsWith("/src/api.ts")) return "export const IN_APP = false;";
      if (file.endsWith("/src/features/capabilities.ts")) return "export const useCapability = () => ({ on: true });";
      if (file.endsWith("/src/features/mentor/api.ts")) return `
        export const mentorView = async () => ({ rules: { after: 3, mentor: "Wise" }, cases: window.reports, lessons: [] });
        export const settle = async action => window.actions.push(action);
        export const forget = unexpected, saveRules = unexpected;
        function unexpected() { throw Error("Unexpected command"); }
      `;
      if (file.endsWith("/src/main.tsx")) return `
        import { createRoot } from "react-dom/client";
        import { MentorPanel } from "./features/mentor/MentorPanel";
        window.actions = [];
        window.reports = [{ id: "first", ts: 1, agent: "Local", mentor: "Wise", report: "First check", stage: "sent", answer: "" }];
        createRoot(document.getElementById("root")).render(
          <MentorPanel ctx={{ members: [], agents: [] }} onClose={() => {}} />
        );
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
  page.on("pageerror", error => errors.push(String(error)));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`);
  const first = page.getByRole("listitem").filter({ hasText: "First check" });
  const draft = first.getByRole("textbox");
  const keep = first.getByRole("button", { name: "Keep as a lesson" });
  await first.getByText("The mentor is answering").waitFor();
  assert.equal(await draft.count(), 0);

  const answer = "Count the separator only once.";
  await page.evaluate(answer => {
    window.reports = [{ ...window.reports[0], stage: "answered", answer }];
    window.__consiliumSignal("mentor/changed");
  }, answer);
  await first.locator("pre").filter({ hasText: answer }).waitFor();
  assert.equal(await draft.inputValue(), answer, "the answer arrives while the panel is open");
  assert.ok(await keep.isEnabled());

  await draft.fill("");
  await page.evaluate(() => {
    const other = { ...window.reports[0], id: "second", report: "Second check", answer: "x".repeat(401) };
    window.reports = [other, ...window.reports];
    window.__consiliumSignal("mentor/changed");
  });
  const second = page.getByRole("listitem").filter({ hasText: "Second check" });
  assert.equal(await second.getByRole("textbox").inputValue(), "x".repeat(400));
  assert.equal(await draft.inputValue(), "", "clearing the draft survives a refresh");
  assert.ok(await keep.isDisabled());

  const edited = "Skip the extra separator.";
  await draft.fill(edited);
  await page.evaluate(() => {
    window.reports = window.reports.slice(1);
    window.__consiliumSignal("mentor/changed");
  });
  await second.waitFor({ state: "detached" });
  assert.equal(await draft.inputValue(), edited);
  assert.deepEqual(await page.evaluate(() => window.actions), []);
  await keep.click();
  assert.deepEqual(await page.evaluate(() => window.actions), [{ id: "first", action: "keep", text: edited }]);
  assert.deepEqual(errors, []);
  console.log("Mentor lesson draft passed.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
