// Opens the panels of the security features in a real browser, in all three themes and at a
// narrow width, and uses their main controls. It uses the browser demo, so no engine is touched.
//   node scripts/check-security-panels-ui.mjs [folder for screenshots]
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const shots = process.argv[2];
if (shots) await mkdir(shots, { recursive: true });
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-security-"));
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 1448, strictPort: false, hmr: false } });
await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch();
const errors = [];

const PANELS = {
  changereview: "Change review", repairloop: "Test-first repair", drills: "Defence drills", evidence: "Evidence packs", pqlink: "Post-quantum link",
};
async function open(theme, param, size = { width: 1360, height: 900 }) {
  const page = await browser.newPage({ viewport: size, reducedMotion: "reduce" });
  page.on("pageerror", (error) => errors.push(`${theme} ${param}: ${error.message}`));
  page.on("console", (line) => { if (line.type() === "error") errors.push(`${theme} ${param}: ${line.text()}`); });
  await page.goto(`${base}?theme=${theme}&scene=cards&step=99&${param}=1`);
  const dialog = page.getByRole("dialog", { name: PANELS[param] });
  await dialog.waitFor();
  await dialog.getByText("Reading…").waitFor({ state: "detached" });
  return { page, dialog };
}
const shoot = (page, name) => (shots ? page.screenshot({ path: join(shots, `${name}.png`) }) : null);
/** Nothing may stick out sideways: a panel scrolls down, never across. */
const across = (dialog) => dialog.evaluate((node) => [...node.querySelectorAll(".kit-dialog-body, .guard-split, .guard-detail")].filter((part) => part.scrollWidth > part.clientWidth + 1).map((part) => part.className));

try {
  for (const theme of ["glass", "retro84", "netrunner"]) {
    for (const param of Object.keys(PANELS)) {
      const { page, dialog } = await open(theme, param);
      assert.deepEqual(await across(dialog), [], `${theme} ${param}`);
      await shoot(page, `${param}-${theme}`);
      await page.close();
    }
  }
  for (const param of Object.keys(PANELS)) {
    const { page, dialog } = await open("glass", param, { width: 520, height: 800 });
    assert.deepEqual(await across(dialog), [], `narrow ${param}`);
    await shoot(page, `${param}-narrow`);
    await page.close();
  }

  // A review is chosen, the readers' points are there, and a rule can be switched off.
  {
    const { page, dialog } = await open("glass", "changereview");
    await dialog.getByRole("button", { name: /Fetch the weather/ }).click();
    await dialog.getByText("Remedy: Remove verify=False").waitFor();
    await dialog.getByRole("button", { name: "Read again" }).click();
    await dialog.getByRole("alert").filter({ hasText: "demo does not ask any AI" }).waitFor();
    await dialog.getByRole("button", { name: "Review whole project" }).click();
    await dialog.getByRole("heading", { name: "The whole project" }).waitFor();
    await dialog.getByRole("tab", { name: "Rules", exact: true }).click();
    const rule = dialog.getByRole("switch", { name: "Certificates are not checked" });
    await rule.click({ force: true });
    await page.waitForFunction(() => [...document.querySelectorAll('.kit-table input[role="switch"]')].some((box) => !box.checked));
    await shoot(page, "changereview-rules");
    await dialog.getByRole("tab", { name: "Your rules" }).click();
    await dialog.getByRole("textbox").fill("{");
    await dialog.getByRole("button", { name: "Save" }).click();
    await dialog.getByRole("alert").filter({ hasText: "line 1" }).waitFor();
    await shoot(page, "changereview-yours");
    // The list is cleared only after a second yes, with the keyboard alone.
    await dialog.getByRole("tab", { name: "Reviews", exact: true }).click();
    await dialog.getByRole("button", { name: "Clear the list" }).press("Enter");
    await dialog.getByText("Clear the list of reviews?").waitFor();
    assert.ok(await dialog.getByRole("button", { name: /The whole project/ }).count(), "nothing is cleared yet");
    await shoot(page, "changereview-clear");
    assert.equal(await page.evaluate(() => document.activeElement?.textContent), "Keep them", "the question has the keyboard");
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Enter");
    await dialog.getByText("No change was reviewed yet.").waitFor();
    await page.close();
  }
  // The change of a repair is read before it is merged, and merging asks once more.
  {
    const { page, dialog } = await open("glass", "repairloop");
    await dialog.getByRole("button", { name: "Show the change" }).click();
    await dialog.getByText("reduce((a, b) => a + b, 0)").waitFor();
    await dialog.getByRole("button", { name: "Merge it" }).click();
    assert.ok(await dialog.getByRole("button", { name: "Not now" }).evaluate((node) => node === document.activeElement && node.getBoundingClientRect().bottom < innerHeight), "the question is in view");
    await shoot(page, "repairloop-merge");
    await dialog.getByRole("button", { name: "Merge", exact: true }).click();
    await dialog.getByText("Merged").first().waitFor();
    assert.equal(await dialog.getByRole("button", { name: "Merge it" }).count(), 0);
    await page.close();
  }
  {
    const { page, dialog } = await open("glass", "drills");
    await dialog.getByText("switched off in Change review").waitFor();
    await dialog.getByRole("button", { name: "Play them now" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".guard-list li").length === 3);
    await page.close();
  }
  {
    const { page, dialog } = await open("glass", "evidence");
    await dialog.getByRole("button", { name: "Check", exact: true }).click();
    await dialog.getByText("Unchanged, signed here").waitFor();
    await dialog.getByRole("button", { name: "Check a folder…" }).click();
    await dialog.getByText("Unchanged, signed by another key").waitFor();
    await shoot(page, "evidence-checked");
    assert.equal(await dialog.getByRole("button", { name: "Make a pack" }).isDisabled(), true, "nothing is made while it is off");
    await page.close();
  }
  // The switch asks for nothing here, and the note beside an ordinary session changes with it.
  {
    const { page, dialog } = await open("glass", "pqlink");
    await dialog.getByRole("switch", { name: /Post-quantum link/ }).click({ force: true });
    await dialog.getByText("The other computer has an older version, or its switch is off.").waitFor();
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
    await page.close();
  }
  assert.deepEqual(errors, []);
  console.log("The security panels work in every theme.");
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
