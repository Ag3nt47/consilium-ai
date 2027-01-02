import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";

const modulePath = process.env.CONSILIUM_PLAYWRIGHT_MODULE;
const playwright = modulePath ? await import(pathToFileURL(modulePath).href) : await import("playwright");
const engine = process.argv[2] ?? "webkit";
assert.ok(["webkit", "chromium"].includes(engine));

const app = await readFile("src/App.tsx", "utf8");
function excerpt(anchor, start, end) {
  const at = app.indexOf(anchor);
  assert.ok(at >= 0 && at === app.lastIndexOf(anchor), "Expected a single " + anchor);
  const first = app.lastIndexOf(start, at);
  const last = app.indexOf(end, at);
  assert.ok(first >= 0 && last > at, "Cannot locate " + anchor);
  return app.slice(first, last + end.length);
}
const draft = excerpt("const DraftBox = memo(", "type DraftHandle =", "\n);");
const effect = excerpt("const receiveQuickPrompt = createQuickPromptReceiver();", "useEffect(() => {", "}, []);");
const entry = resolve("scripts/fixtures/quick-prompt-retry.tsx");
const source = await readFile(entry, "utf8");
const { output } = await build({
  configFile: false,
  publicDir: false,
  plugins: [{
    name: "quick-prompt-fixture",
    load(id) {
      if (id === entry) return source.replace("/* DRAFT_BOX */", () => draft)
        .replace("/* SUMMON_EFFECT */", () => effect);
    },
  }],
  build: { write: false, rollupOptions: { input: entry } },
});
const code = output.find(file => file.type === "chunk" && file.isEntry).code;
const css = output.find(file => file.fileName.endsWith(".css")).source;
const browser = await playwright[engine].launch();
try {
  const page = await browser.newPage({ serviceWorkers: "block" });
  page.setDefaultTimeout(8000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  const origin = "https://prompt.invalid";
  const html = '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="/app.css"><div id="root"></div><script type="module" src="/app.js"></script>';
  const files = new Map([["/", ["text/html", html]], ["/editor", ["text/html", html]],
    ["/app.js", ["application/javascript", code]], ["/app.css", ["text/css", css]]]);
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    const asset = url.origin === origin && files.get(url.pathname);
    if (!asset) return route.abort();
    return route.fulfill({ contentType: asset[0], body: asset[1] });
  });
  await page.goto(origin);
  const main = chat => page.locator('[data-chat="' + chat + '"] [data-draft]');
  const button = name => page.getByRole("button", { name, exact: true });
  const prompt = page.frameLocator("iframe");
  const field = prompt.getByRole("textbox");
  const note = "cedar\nbirch";
  const trace = () => page.evaluate(() => window.trace);
  await button("Open prompt").click();
  await field.fill(note);
  await field.press("Enter");
  await prompt.getByRole("alert").waitFor();
  assert.match(await prompt.getByRole("alert").innerText(), /^No confirmation\./);
  assert.equal(await field.inputValue(), note);
  const first = "Draft A\n\n" + note;
  assert.equal(await main("A").inputValue(), first);
  const initial = await trace();
  assert.equal(initial.commands.length, 1);
  const id = initial.commands[0].id;
  const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  assert.match(id, uuid);
  const offer = { current: "A", command: "finish_quick_prompt", id, text: note };
  assert.deepEqual(initial, { commands: [offer], receipts: [id], sends: [] });

  await button("Conversation B").click();
  await main("B").fill("Draft B  ");
  assert.equal(await field.inputValue(), note);
  await prompt.getByRole("button", { name: "Add to draft" }).click();
  await page.locator("iframe").waitFor({ state: "detached" });
  const retry = { ...offer, current: "B" };
  assert.deepEqual(await trace(), { commands: [offer, retry], receipts: [id, id], sends: [] });
  assert.equal(await main("B").inputValue(), "Draft B  ");
  assert.equal(await main("A").inputValue(), first);

  // A new prompt must still deliver identical text to the active conversation.
  await button("Open prompt").click();
  await field.fill(note);
  await field.press("Enter");
  await page.locator("iframe").waitFor({ state: "detached" });
  const final = await trace();
  const fresh = final.commands[2].id;
  assert.match(fresh, uuid);
  assert.notEqual(fresh, id);
  assert.deepEqual(final, { commands: [offer, retry, { ...retry, id: fresh }], receipts: [id, id, fresh], sends: [] });
  assert.equal(await main("B").inputValue(), "Draft B  \n\n" + note);
  await button("Conversation A").click();
  await main("A").waitFor();
  assert.equal(await main("A").inputValue(), first);
  assert.deepEqual(errors, []);
  console.log(engine, browser.version(), "passed lost receipt, unchanged retry across drafts, independent identical note and zero sends");
} finally {
  await browser.close();
}
