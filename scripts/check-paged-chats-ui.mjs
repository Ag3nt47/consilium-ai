// Opens a long invented conversation in a real browser, whole and in parts, and checks that both
// ways end with the same messages and that nothing moves while the older ones arrive.
//   node scripts/check-paged-chats-ui.mjs [messages]        (needs the playwright package and Chromium)
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const messages = Number(process.argv[2] ?? 6_000);
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-paged-"));
const page = (parts) => `<!doctype html><html><head><meta charset="utf-8"></head><body><div id="root"></div><script type="module">
import React from "react";
import { createRoot } from "react-dom/client";
import { loadDemo } from "/src/demo-data";
import "/src/styles.css";
await loadDemo();
const { demoApi } = await import("/src/demo");
const words = "A sentence that stands for a longer answer of an AI. ".repeat(20), start = Date.now() - 90_000_000;
demoApi.load = async (conversation) => {
  // What crosses into the window is JSON, so a copy of it is made as there.
  const all = Array.from({ length: ${messages} }, (_, index) => ({ id: "m" + index, seq: index + 1, ts: start + index * 1000, conversation, sender: index % 3 ? "claude" : "human", kind: "message", to: [], text: "Message " + index + ". " + words, requests: [], add_ai: [] }));
  window.reads = (window.reads ?? 0) + 1;
  // While parts are read, hold back everything after the first until the check says so.
  if (${parts} && window.reads > 1) await new Promise((resolve) => { window.release = resolve; });
  return JSON.parse(JSON.stringify(all));
};
const { setCapability } = await import("/src/features/capabilities");
if (${parts}) await setCapability("paged_chats", true);
const { default: App } = await import("/src/App");
createRoot(document.getElementById("root")).render(React.createElement(App));
</script></body></html>`;
const server = await createServer({
  cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{ name: "fixture", configureServer(vite) {
    vite.middlewares.use(async (request, response, next) => {
      const found = /^\/__paged__\/(parts|whole)$/.exec(request.url ?? "");
      if (!found) return next();
      response.setHeader("content-type", "text/html");
      response.end(await vite.transformIndexHtml(request.url, page(found[1] === "parts")));
    });
  } }],
});
await server.listen();
const browser = await chromium.launch();
const errors = [];
const drawn = (tab) => tab.evaluate(() => [...document.querySelector(".messages").textContent.matchAll(/Message (\d+)\. /g)].map((match) => Number(match[1])));
/** The message at the upper edge of the view, and how far from the edge it stands. */
const inView = (tab) => tab.locator(".messages").evaluate((list) => {
  const top = list.getBoundingClientRect().top;
  for (const element of list.querySelectorAll('[id^="message-"], [id^="msg-"], .msg')) {
    const box = element.getBoundingClientRect(), found = /Message (\d+)\. /.exec(element.textContent);
    if (found && box.bottom > top + 1) return { message: Number(found[1]), at: Math.round(box.top - top) };
  }
  return null;
});
try {
  const ends = {};
  for (const way of ["whole", "parts"]) {
    const tab = await browser.newPage({ viewport: { width: 1280, height: 900 }, reducedMotion: "reduce" });
    tab.on("pageerror", (error) => errors.push(`${way}: ${error.message}`));
    await tab.goto(`http://127.0.0.1:${server.httpServer.address().port}/__paged__/${way}`);
    await tab.getByText("Caching strategy for the image service").first().click();
    await tab.waitForFunction((last) => document.querySelector(".messages")?.textContent.includes(`Message ${last}. `), messages - 1, { timeout: 60_000 });
    if (way === "parts") {
      await tab.waitForFunction(() => window.release);
      const before = await drawn(tab);
      assert.equal(before.at(-1), messages - 1);
      await tab.locator(".messages").hover();
      await tab.mouse.wheel(0, -700);
      await tab.waitForTimeout(600);
      const place = await inView(tab);
      assert.ok(place);
      // Every part that is still to come waits in `release` in turn.
      for (;;) {
        const more = await tab.evaluate(async () => { const go = window.release; window.release = null; go?.(); await new Promise((resolve) => setTimeout(resolve, 400)); return Boolean(window.release); });
        if (!more) break;
      }
      assert.deepEqual(await drawn(tab), before, "the drawn messages stay when the older ones arrive");
      const now = await inView(tab);
      assert.ok(now.message === place.message && Math.abs(now.at - place.at) <= 2, `the view moved from ${JSON.stringify(place)} to ${JSON.stringify(now)}`);
    }
    // Back to the first message, 120 at a time.
    const earlier = tab.getByRole("button", { name: /earlier/i });
    for (let press = 0; press < 3; press++) await earlier.first().click();
    const shown = await drawn(tab);
    assert.deepEqual(shown, Array.from({ length: shown.length }, (_, index) => messages - shown.length + index), `${way}: no message is missing or twice`);
    ends[way] = { label: await tab.locator(".earlier-messages .muted").textContent(), shown: shown.length };
    await tab.close();
  }
  assert.equal(ends.parts.label, ends.whole.label, "both ways know the same number of earlier messages");
  assert.equal(ends.parts.shown, ends.whole.shown);
  assert.deepEqual(errors, []);
  console.log(`${messages} messages: the same in parts and whole, and the view did not move. ${ends.whole.label.trim()}.`);
} finally {
  await browser.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
