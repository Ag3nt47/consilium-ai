// Run with Playwright and Chromium installed. Capture the text passed to the clipboard.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-offline-skills-"));
let server, browser;
try {
  server = await createServer({
    configFile: false, publicDir: false, cacheDir, logLevel: "error",
    server: { host: "127.0.0.1", port: 0, hmr: false },
    optimizeDeps: { noDiscovery: true, include: ["react", "react-dom/client", "react/jsx-dev-runtime"] },
    plugins: [{
      name: "offline-skills-fixture", enforce: "pre",
      transform(_, id) {
        if (id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return `
          import { createRoot } from "react-dom/client";
          import OfflineSkills from "./OfflineSkills";
          window.copies = [];
          createRoot(document.getElementById("root")).render(
            <OfflineSkills copyText={async text => { window.copies.push(text); }} />
          );`;
      },
    }],
  });
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`);
  await page.getByText("Offline skills", { exact: true }).click();
  const skill = id => page.getByLabel(`Include ${id} in handoff`, { exact: true });
  const copy = page.getByRole("button", { name: "Copy selected skills" });
  const expected = [];
  async function checkCopy(...ids) {
    const cli = execFileSync(process.execPath, ["scripts/offline-skills.mjs", "--export", ...ids], { encoding: "utf8" });
    expected.push(cli);
    await copy.click();
    await page.getByText("Skill handoff copied.", { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.copies), expected);
  }

  assert.ok(await copy.isDisabled());
  await skill("model-fit").check();
  await skill("local-preflight").check();
  await checkCopy("model-fit", "local-preflight");
  await skill("model-fit").uncheck();
  await checkCopy("local-preflight");
  await skill("model-fit").check();
  await checkCopy("local-preflight", "model-fit");
  assert.deepEqual(errors, []);
  console.log("Offline skills matched CLI exports in both selection orders and after deselection.");
} finally {
  await browser?.close();
  await server?.close();
  await rm(cacheDir, { recursive: true, force: true });
}
