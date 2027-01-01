// Real chat window, synthetic in-memory data. No desktop IPC, disk reads or timing thresholds.
//   CONSILIUM_CHROMIUM=/path/to/chromium node scripts/check-paged-chats-ui.mjs [messages]
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";
import { TRANSCRIPT_STEP, TRANSCRIPT_WINDOW } from "../src/transcript-window.mjs";

const { chromium } = createRequire(import.meta.url)("playwright");
const messages = Number(process.argv[2] ?? 6_000);
assert.ok(Number.isSafeInteger(messages) && messages > 240 && messages <= 50_000, "Choose 241 to 50,000 messages.");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-paged-"));
const html = `<!doctype html><html><head><meta charset="utf-8"></head><body><div id="root"></div><script type="module">
import React from "react";
import { createRoot } from "react-dom/client";
import { loadDemo } from "/src/demo-data";
import "/src/styles.css";
await loadDemo();
const { api } = await import("/src/api");
const { setCapability } = await import("/src/features/capabilities");
const { default: App } = await import("/src/App");
const initial = (await api.list())[0];
const modes = ["whole", "parts", "scroll"];
const targets = modes.map((mode, i) => ({
  id: "00000000-0000-4000-8000-00000000001" + i, title: "Fixture " + mode,
  created: initial.created - i - 1, updated: initial.updated - i - 1, workspace: null,
}));
api.list = async () => [initial, ...targets];
const originalLoad = api.load;
const words = "A sentence that stands for a longer answer of an AI. ".repeat(20);
const count = ${messages}, first = Date.now() - count * 1000;
window.prepare = async mode => {
  if (!await setCapability("paged_chats", mode !== "whole")) throw new Error("Cannot set paging mode");
  const conversation = targets[modes.indexOf(mode)].id;
  // Generate data before the click. The demo's page reader asks for length and slice
  // on every read. Round-trip only what it asks for, never the entire log per page.
  const all = Array.from({ length: count }, (_, index) => ({
    id: mode + "-" + index, seq: index + 1, ts: first + index * 1000, conversation,
    sender: index % 3 ? "claude" : "human", kind: "message", to: [],
    text: "Message " + index + ". " + words, requests: [], add_ai: [],
  }));
  const stats = window.stats = { mode, ranges: [] };
  function copy(start, end) {
    stats.ranges.push([start, end]);
    return JSON.parse(JSON.stringify(all.slice(start, end)));
  }
  const paged = all.slice();
  paged.slice = copy;
  api.load = async id => {
    if (id !== conversation) return originalLoad(id);
    if (mode === "whole") return copy(0, count);
    if (mode === "scroll" && stats.ranges.length === 1) {
      await new Promise(resolve => { window.release = resolve; });
    }
    return paged;
  };
};
createRoot(document.getElementById("root")).render(React.createElement(App));
</script></body></html>`;
const server = await createServer({
  cacheDir, logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false, watch: null },
  plugins: [{ name: "fixture", configureServer(vite) {
    vite.middlewares.use(async (request, response, next) => {
      if (request.url !== "/__paged__") return next();
      response.setHeader("content-type", "text/html");
      response.end(await vite.transformIndexHtml(request.url, html));
    });
  } }],
});

const drawn = tab => tab.locator(".messages article.msg").evaluateAll(rows =>
  rows.map(row => Number(/Message (\d+)\./.exec(row.textContent)?.[1])));

const inView = tab => tab.locator(".messages").evaluate(list => {
  const top = list.getBoundingClientRect().top;
  for (const row of list.querySelectorAll("article.msg")) {
    const box = row.getBoundingClientRect();
    if (box.bottom > top + 1) return { id: row.id, at: Math.round(box.top - top) };
  }
  return null;
});

async function open(tab, mode) {
  await tab.locator(".chat-select-btn").evaluate(button => button.click());
  const target = tab.getByRole("menuitem", { name: "Fixture " + mode, exact: true });
  await target.waitFor();
  await tab.evaluate(mode => window.prepare(mode), mode);
  // Sample browser frames inside the page so Playwright polling and round trips
  // cannot inflate the measurements. A frame is a layout observation, not a paint trace.
  await target.evaluate((item, { count, size }) => {
    const stats = window.stats;
    const start = performance.now();
    item.click();
    function observe() {
      const list = document.querySelector(".messages");
      const newest = document.getElementById("msg-" + stats.mode + "-" + (count - 1));
      if (list && newest) {
        const box = list.getBoundingClientRect();
        const rows = list.querySelectorAll("article.msg");
        if (stats.visible == null && [...rows].some(row => {
          const rect = row.getBoundingClientRect();
          return rect.bottom > box.top && rect.top < box.bottom && rect.height > 0;
        })) stats.visible = performance.now() - start;
        const countLabel = list.querySelector(".earlier-messages .muted")?.textContent ?? "";
        if (stats.visible != null && rows.length === size && countLabel.startsWith((count - size).toLocaleString() + " earlier")) {
          stats.full = performance.now() - start;
          return;
        }
      }
      requestAnimationFrame(observe);
    }
    requestAnimationFrame(observe);
  }, { count: messages, size: TRANSCRIPT_WINDOW });
}

function verifyRanges({ mode, ranges }) {
  let cursor = messages;
  for (const [start, end] of ranges) {
    assert.equal(end, cursor, mode + ": gaps or duplicate reads");
    assert.ok(start < end && start >= 0);
    cursor = start;
  }
  assert.equal(cursor, 0, mode + ": reached the beginning of the conversation");
  assert.equal(ranges.length === 1, mode === "whole");
}

const suffix = length => Array.from({ length }, (_, i) => messages - length + i);
let browser, tab;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CONSILIUM_CHROMIUM });
  tab = await browser.newPage({ viewport: { width: 1280, height: 900 }, locale: "en-US", reducedMotion: "reduce" });
  const errors = [];
  tab.on("pageerror", error => { errors.push(error.message); console.error(error.message); });
  tab.setDefaultTimeout(90_000);
  console.error("Loading the Vite demo…");
  await tab.goto(`http://127.0.0.1:${server.httpServer.address().port}/__paged__`);
  await tab.locator(".messages article.msg").first().waitFor();
  const measurements = [];
  for (const mode of ["whole", "parts", "scroll"]) {
    console.error("Opening " + mode + " fixture…");
    await open(tab, mode);
    let anchor;
    if (mode === "scroll") {
      await tab.waitForFunction(() => window.release && window.stats.visible != null);
      assert.deepEqual(await drawn(tab), suffix(TRANSCRIPT_WINDOW));
      await tab.locator(".messages").hover();
      await tab.mouse.wheel(0, -700);
      await tab.waitForFunction(() => {
        const list = document.querySelector(".messages");
        return list.scrollHeight - list.scrollTop - list.clientHeight > 300;
      });
      anchor = await inView(tab);
      assert.ok(anchor);
      await tab.evaluate(() => window.release());
    }
    await tab.waitForFunction(() => window.stats.full != null);
    const stats = await tab.evaluate(() => window.stats);
    verifyRanges(stats);
    console.error(mode + ": read " + stats.ranges.length + " range(s), verifying the transcript…");
    assert.deepEqual(await drawn(tab), suffix(TRANSCRIPT_WINDOW));
    if (anchor) {
      const now = await inView(tab);
      assert.ok(now && now.id === anchor.id && Math.abs(now.at - anchor.at) <= 2,
        `View moved from ${JSON.stringify(anchor)} to ${JSON.stringify(now)}`);
      continue;
    }
    measurements.push({ mode, reads: stats.ranges.length, firstVisibleMs: Math.round(stats.visible), fullHistoryMs: Math.round(stats.full) });
    // Expand the transcript window outside the measurement. Check exact order,
    // including the seam where the first 240 entries meet the older history.
    for (let n = 1; n <= 2 && TRANSCRIPT_WINDOW + (n - 1) * TRANSCRIPT_STEP < messages; n++) {
      const expected = Math.min(messages, TRANSCRIPT_WINDOW + n * TRANSCRIPT_STEP);
      await tab.locator(".messages .earlier-messages button").evaluate(button => button.click());
      await tab.waitForFunction(length => document.querySelectorAll(".messages article.msg").length === length, expected);
      assert.deepEqual(await drawn(tab), suffix(expected));
    }
  }
  assert.deepEqual(errors, []);
  console.log(JSON.stringify({ fixture: "Synthetic browser demo, one sample per mode, no scripted delay", messages, measurements }));
  console.log("All ranges, visible message order and counts agree. Scroll anchor preserved in a separate paused run (excluded from timings).");
} catch (error) {
  if (tab) console.error(await tab.evaluate(() => ({
    stats: window.stats,
    rows: document.querySelectorAll(".messages article.msg").length,
    earlier: document.querySelector(".earlier-messages .muted")?.textContent,
    latest: document.querySelector(".messages article.msg:last-of-type")?.id,
  })).catch(() => "The fixture could not load."));
  throw error;
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
