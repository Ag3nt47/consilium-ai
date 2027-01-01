// Drives the search of files in a real browser, in all three themes, with the browser demo's
// invented files: no engine, app data or account is touched.
//   node scripts/check-retrieval-ui.mjs [folder for screenshots]      (needs playwright and Chromium)
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const shots = process.argv[2];
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-retrieval-"));
const server = await createServer({ cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: Number(process.env.PORT ?? 0), strictPort: false, hmr: false } });
await server.listen();
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });
const errors = [];

async function open(theme, query, size = { width: 1440, height: 900 }) {
  const page = await browser.newPage({ viewport: size, reducedMotion: "reduce" });
  page.on("pageerror", (error) => errors.push(`${theme}: ${error.message}`));
  page.on("console", (message) => { if (message.type() === "error") errors.push(`${theme}: ${message.text()}`); });
  await page.goto(`${base}?theme=${theme}&scene=cards&step=99&${query}`);
  await page.locator(".kit-dialog").waitFor();
  return page;
}
const shoot = (page, name) => (shots ? page.screenshot({ path: join(shots, `${name}.png`) }) : undefined);
/** Turns a switch in the open panel; one that lets the AIs do more is confirmed. */
async function turnOn(page, id) {
  const part = page.locator(`[data-capability="${id}"]`);
  await part.getByRole("switch").click();
  const sure = part.getByRole("button", { name: "Turn on" });
  if (await sure.count()) await sure.click();
}

const checks = {
  async library(theme) {
    const page = await open(theme, "library=1");
    await turnOn(page, "library");
    await page.getByRole("button", { name: "Prepare local index" }).click();
    await page.getByText(/Prepared 412 files/).waitFor();
    const field = page.getByRole("searchbox", { name: "What to look for" });
    await field.fill("signing the installer");
    await page.keyboard.press("Enter");
    const hits = page.locator(".library-hit");
    await hits.first().waitFor();
    assert.equal(await hits.count(), 3);
    assert.match(await hits.first().textContent(), /docs\/release\.md:41-43/);
    assert.ok(await page.locator(".library-hit mark").count() > 0);
    await page.locator('.library-lines li[data-inside]').first().waitFor();
    assert.equal(await page.locator(".library-lines li[data-inside]").first().getAttribute("value"), "41", "the line numbers are the file's own");
    await hits.first().focus();
    await page.keyboard.press("ArrowDown");
    assert.equal(await hits.nth(1).getAttribute("aria-pressed"), "true");
    await shoot(page, `library-${theme}`);
    await page.getByRole("button", { name: "Put in the message" }).click();
    assert.match(await page.locator("textarea[data-draft]").first().inputValue(), /From scripts\/sign\.mjs:12-16:\n```text\nexport async/);

    await field.fill("zebra");
    await page.keyboard.press("Enter");
    await page.getByText("Nothing in this folder fits.").waitFor();
    await page.getByRole("combobox", { name: "In" }).selectOption({ label: "Second brain (vault)" });
    await page.getByText(/Prepared 412 files/).waitFor({ state: "detached" });
    await page.getByRole("button", { name: "Prepare local index" }).click();
    await page.getByText(/Prepared 118 files/).waitFor();
    await field.fill("tag:project");
    await page.keyboard.press("Enter");
    await page.getByRole("button", { name: "Open in Obsidian" }).waitFor();
    await page.getByText("Linked from Trial run").waitFor();
    await page.getByRole("button", { name: "Open in Obsidian" }).click();
    await page.getByText("The demo has no files to open.").waitFor();

    await page.getByRole("tab", { name: "Folders" }).click();
    await turnOn(page, "library_passages");
    const vault = page.locator(".library-folder").nth(1);
    await vault.getByRole("switch", { name: "Passages for the AIs" }).click();
    await page.getByText("Give the AIs passages of Second brain?").waitFor();
    assert.equal(await vault.getByRole("switch", { name: "Passages for the AIs" }).isChecked(), false, "nothing is given before the answer");
    await shoot(page, `library-folders-${theme}`);
    await page.locator(".kit-dialog").getByRole("button", { name: "Allow" }).click();
    await page.waitForFunction(() => document.querySelectorAll(".library-folder")[1].querySelector("input").checked);
    await page.getByRole("button", { name: "Add Recipes" }).click();
    await page.locator(".library-folder", { hasText: "/home/you/Recipes" }).waitFor();
    // A project that another chat shared is seen from here, and can be unticked.
    const other = page.locator(".library-folder", { hasText: "Project of another chat" });
    await other.getByRole("switch", { name: "Linked computers may search it" }).click();
    await other.waitFor({ state: "detached" });
    await turnOn(page, "library_linked");
    await page.getByRole("tab", { name: "Compare copies" }).click();
    await page.getByRole("button", { name: "Compare" }).click();
    await page.getByText("407 text matches after normalizing whitespace, 3 differ, 1 is only here, 1 is only there.").waitFor();
    await page.getByText("412 indexed paths across both copies. Showing 5 of 5 differences.").waitFor();
    await page.getByText("Different, equal or missing timestamps").waitFor();
    await page.getByText("docs/checklist.md", { exact: true }).waitFor();
    await shoot(page, `library-copies-${theme}`);
    await page.getByRole("tab", { name: "Search" }).click();
    await page.getByRole("switch", { name: "Ask linked computers too" }).click();
    await field.fill("signing the installer");
    await page.keyboard.press("Enter");
    await page.getByText("Studio: It is not connected.").waitFor();
    await page.getByText("Same in 2 places").first().waitFor();
    await shoot(page, `library-linked-${theme}`);
    await page.close();
    const small = await open(theme, "library=1", { width: 760, height: 900 });
    await turnOn(small, "library");
    await small.getByRole("searchbox", { name: "What to look for" }).fill("installer");
    await small.keyboard.press("Enter");
    await small.locator(".library-hit").first().waitFor();
    assert.equal(await small.locator(".kit-dialog-body").evaluate((node) => node.scrollWidth <= node.clientWidth), true, "nothing runs out of a narrow window");
    await small.close();
  },

  async proofs(theme) {
    const page = await open(theme, "proofs=1");
    await turnOn(page, "proof_check");
    await page.getByRole("button", { name: /square_even/ }).click();
    const check = page.getByRole("button", { name: "Check this proof" });
    await check.click();
    await page.getByText("Let Lean 4.20.0 read this proof once?").waitFor();
    assert.match(await page.locator(".kit-exact").textContent(), /sorry/, "the whole text is shown before it is checked");
    await page.getByRole("switch", { name: "Use the project's built libraries" }).click();
    await page.getByText("can run code of their own when they are loaded").waitFor();
    await shoot(page, `proofs-ask-${theme}`);
    await page.getByRole("button", { name: "Check it" }).click();
    await page.getByText("A proof has a gap that was left open").waitFor();
    await page.getByRole("button", { name: /even_add_even/ }).click();
    await check.click();
    await page.getByRole("button", { name: "Check it" }).click();
    await page.getByText("Lean 4.20.0 accepts 1 theorem with no gap").waitFor();
    await shoot(page, `proofs-${theme}`);
    await page.getByRole("button", { name: "Put in the message" }).click();
    assert.match(await page.locator("textarea[data-draft]").first().inputValue(), /checked by Lean 4\.20\.0: Proved\./);
    await page.getByRole("button", { name: "Write one here" }).click();
    await page.getByRole("textbox", { name: "The proof" }).fill("theorem a : True := trivial\n#eval 1");
    await check.click();
    await page.getByText("Line 2 has “#eval”.").waitFor();
    await page.getByRole("combobox", { name: "Written for" }).selectOption("coq");
    await page.getByText("Coq is not installed on this computer.").waitFor();
    assert.equal(await check.isDisabled(), true);
    await page.close();
  },

  async rehearsal(theme) {
    const page = await open(theme, "rehearsal=1");
    await turnOn(page, "rehearsal");
    await page.getByRole("textbox", { name: "Check that it still works" }).fill("npm test");
    await page.getByRole("button", { name: "Get it ready" }).click();
    await page.getByText("1,204 files, 14.8 MB").waitFor();
    await page.getByText("The command and the check run as you.").waitFor();
    await shoot(page, `rehearsal-ask-${theme}`);
    await page.getByRole("button", { name: "Rehearse it now" }).click();
    await page.getByText("The check passed before the change and fails after it. 2 files came out different.").waitFor();
    assert.equal(await page.locator('.rehearsal-file [data-kind="more"]').count(), 4);
    await page.getByText("The copy had 1,204 files").scrollIntoViewIfNeeded();
    await shoot(page, `rehearsal-${theme}`);
    await page.getByRole("button", { name: "Put in the message" }).click();
    assert.match(await page.locator("textarea[data-draft]").first().inputValue(), /I rehearsed this on a copy of the project: Breaks the check\./);
    await page.getByRole("button", { name: "Make these changes in the project" }).click();
    await page.getByText("In the project", { exact: true }).waitFor();
    await page.getByRole("combobox", { name: "From the chat" }).selectOption("");
    await page.getByRole("textbox", { name: "The command" }).fill("sudo rm -rf x");
    await page.getByRole("button", { name: "Get it ready" }).click();
    await page.getByText("A rehearsal does not ask for administrator rights").waitFor();
    await page.close();
  },

  async speculation(theme) {
    const page = await open(theme, "speculation=1");
    await turnOn(page, "speculation");
    await page.getByText("Ollama starts this model by itself").waitFor();
    await page.getByRole("radio", { name: /small second model/ }).click();
    await page.getByRole("combobox", { name: "Second model" }).waitFor();
    assert.equal(await page.getByRole("combobox", { name: "Second model" }).locator("option").count(), 1, "one that does not fit is not offered");
    await page.getByText("The server still runs with the earlier choice.").waitFor();
    await page.getByRole("button", { name: "Turn it off and on" }).click();
    await page.getByRole("button", { name: "Measure it as it runs now" }).click();
    await page.getByText("44% faster on new text, 87% faster where it repeats text.").waitFor();
    assert.equal(await page.getByText("Not in use yet").count(), 0);
    await shoot(page, `speculation-${theme}`);
    await page.close();
  },

  async picture(theme) {
    const page = await open(theme, "uipicture=1");
    await turnOn(page, "ui_from_picture");
    const frame = page.frameLocator(".screen-fit iframe");
    await frame.getByRole("heading", { name: "Welcome back" }).waitFor();
    await page.getByRole("tab", { name: "Only what differs" }).click();
    await page.waitForFunction(() => new DOMMatrix(getComputedStyle(document.querySelector(".screen-fit iframe")).transform).a > 1);
    await shoot(page, `picture-difference-${theme}`);
    await page.getByRole("tab", { name: "One over the other" }).click();
    const stage = await page.locator(".screen-stage").boundingBox();
    await page.locator(".screen-catch").click({ position: { x: stage.width / 2, y: stage.height * 0.755 } });
    await page.getByRole("textbox", { name: "What differs at mark 1" }).fill("the button is green in the picture");
    await shoot(page, `picture-${theme}`);
    const cross = page.getByRole("button", { name: /^Mark a place that differs/ });
    await page.getByRole("textbox", { name: "What differs at mark 1" }).focus();
    await page.keyboard.press("Shift+Tab");
    assert.equal(await cross.evaluate((node) => node === document.activeElement), true, "the picture is reached with the Tab key");
    for (const key of ["Shift+ArrowUp", "Shift+ArrowUp", "ArrowLeft"]) await page.keyboard.press(key);
    await page.locator(".screen-spot").waitFor();
    await shoot(page, `picture-keyboard-${theme}`);
    await page.keyboard.press("Enter");
    assert.equal(await page.locator(".screen-mark").nth(1).evaluate((node) => `${node.style.left} ${node.style.top}`), "49% 30%");
    await page.getByRole("textbox", { name: "What differs at mark 2" }).fill("this line is lower");
    await page.getByRole("button", { name: "Send to Claude" }).click();
    await page.getByRole("combobox", { name: "Page", exact: true }).waitFor();
    await page.waitForFunction(() => document.querySelector(".screen-fit iframe").srcdoc.includes("#1d6b4f;color"));
    await page.getByRole("tab", { name: "Side by side" }).click();
    await frame.getByRole("heading", { name: "Welcome back" }).waitFor();
    await page.waitForFunction(() => new DOMMatrix(getComputedStyle(document.querySelector(".screen-fit iframe")).transform).a > 0.5);
    await shoot(page, `picture-beside-${theme}`);
    await page.getByRole("button", { name: "Start with another picture" }).click();
    const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
    await page.locator('.screen-choose input[type="file"]').setInputFiles({ name: "note.txt", mimeType: "text/plain", buffer: png });
    await page.getByText("Choose a PNG, JPEG").waitFor();
    await page.locator('.screen-choose input[type="file"]').setInputFiles({ name: "one.png", mimeType: "image/png", buffer: png });
    await page.getByText("1 by 1 pixels, taken at").waitFor();
    await page.getByRole("button", { name: /^Send it to/ }).click();
    await page.getByRole("tab", { name: "Side by side" }).waitFor();
    await page.close();
  },
};

try {
  for (const theme of ["netrunner", "glass", "retro84"]) {
    for (const [name, check] of Object.entries(checks)) {
      if (process.env.ONLY && process.env.ONLY !== name) continue;
      await check(theme);
      console.log(`${theme}: ${name} works`);
    }
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
