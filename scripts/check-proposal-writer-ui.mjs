// Run with Playwright and Chromium installed. The fixture intercepts proposal requests and simulates roster refreshes.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-proposal-writer-"));
const server = await createServer({
  cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, hmr: false },
  optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  plugins: [{
    name: "proposal-writer-fixture", enforce: "pre",
    transform(_, id) {
      const file = id.replaceAll("\\", "/");
      if (file.endsWith("/src/features/capabilities.ts")) return "export const useCapability = () => ({ on: true });";
      if (file.endsWith("/src/api.ts")) return "export const api = {};";
      if (file.endsWith("/src/features/evolve/Changes.tsx")) return "export const Changes = () => null;";
      if (file.endsWith("/src/features/backend.ts")) return `
        export const sentence = String;
        export const useEngine = () => ({ data: window.view, refresh: async () => {} });
        export const command = name => async args => {
          if (name !== "update_proposal_ask") throw Error(name);
          window.requests.push(args);
        };
      `;
      if (file.endsWith("/src/main.tsx")) return `
        import { createRoot } from "react-dom/client";
        import { ProposalsPanel } from "./features/update-proposals/ProposalsPanel";
        const root = createRoot(document.getElementById("root"));
        window.requests = [];
        window.show = (ready, checks = ["npm test"]) => {
          window.view = { subjects: [], proposals: [], ready, checks, project: "/fixture" };
          root.render(<ProposalsPanel ctx={{ conversation: "chat", agents: [], toast() {} }} onClose={() => {}} />);
        };
        window.show(["Ada", "Lin"]);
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
  await page.getByRole("tab", { name: "New proposal" }).click();
  const form = page.locator(".evolve-form");
  const writer = form.getByRole("combobox"), start = form.getByRole("button", { name: "Ask to start" });
  const draft = form.getByLabel("In your words");
  const submit = () => form.evaluate(node => node.requestSubmit());
  await draft.fill("Improve startup");
  await writer.selectOption("Lin");
  await page.evaluate(() => window.show(["Lin", "Ada", "Mo"]));
  await writer.locator('option[value="Mo"]').waitFor({ state: "attached" });
  assert.equal(await writer.inputValue(), "Lin", "reordering keeps the chosen writer");
  await page.evaluate(() => window.show(["Ada", "Mo"]));
  await writer.locator('option[value="Lin"]').waitFor({ state: "detached" });
  assert.equal(await writer.inputValue(), "", "a missing writer must not look like a replacement");
  assert.ok(await start.isDisabled());
  assert.doesNotMatch(await form.innerText(), /reviews it\./);
  await submit();
  assert.deepEqual(await page.evaluate(() => window.requests), []);

  await page.evaluate(() => window.show(["Ada", "Lin"]));
  await writer.locator('option[value="Lin"]').waitFor({ state: "attached" });
  assert.equal(await writer.inputValue(), "Lin", "the original writer can return without replacing the draft");
  assert.ok(await start.isEnabled());
  await page.evaluate(() => window.show([]));
  await form.getByText(/No writer is available/).waitFor();
  assert.ok(await writer.isDisabled());
  assert.ok(await start.isDisabled());
  await page.evaluate(() => window.show(["Mo"]));
  await writer.locator('option[value="Mo"]').waitFor({ state: "attached" });
  assert.equal(await writer.inputValue(), "");
  await writer.selectOption("Mo");
  assert.equal(await draft.inputValue(), "Improve startup");
  assert.ok(await start.isEnabled(), "an ordinary proposal allows one AI");
  await form.getByLabel(/Watch this commit/).check();
  assert.ok(await start.isDisabled());
  await submit();
  await page.evaluate(() => window.show(["Ada", "Mo"], []));
  await form.getByText(/Ada reviews it/).waitFor();
  assert.ok(await start.isDisabled());
  await submit();
  assert.deepEqual(await page.evaluate(() => window.requests), [], "a watch needs a reviewer and checks");
  await page.evaluate(() => window.show(["Ada", "Mo"]));
  await start.click();
  assert.deepEqual(await page.evaluate(() => window.requests.map(r => [r.writer, r.subject.source])), [["Mo", "watch"]]);
  assert.deepEqual(errors, []);
  console.log("Proposal writer refresh passed.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
