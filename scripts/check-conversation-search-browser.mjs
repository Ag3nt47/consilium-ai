import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { build } from "vite";

const playwright = process.env.CONSILIUM_PLAYWRIGHT_MODULE
  ? await import(pathToFileURL(process.env.CONSILIUM_PLAYWRIGHT_MODULE).href)
  : await import("playwright");

// Hold the second response until after Enter so the race is deterministic.
const entry = `
  import React from "react";
  import { createRoot } from "react-dom/client";
  import { ConversationSearch } from "/src/ConversationSearch.tsx";
  window.opened = [];
  createRoot(document.getElementById("root")).render(React.createElement(ConversationSearch, {
    agents: [], current: null,
    onOpen: (...args) => window.opened.push(args), onClose: () => {},
  }));
`;
const api = `
  import { searchLoaded } from "/src/conversation-search.mjs";
  const chats = [{ id: "blue", title: "Cobalt", updated: 2 }, { id: "tree", title: "Birch", updated: 1 }];
  const events = id => [{ id: id + "-hit", ts: 1, sender: "human", kind: "message",
    text: id === "blue" ? "Jade 817" : "Jade 421" }];
  export const senderName = () => "You";
  export const api = {
    meaningStatus: async () => ({ on: false }),
    searchConversations: async query => {
      if (query === "jade 421") await new Promise(resolve => { window.finishSearch = resolve; });
      return searchLoaded(chats, events, query);
    },
  };
`;
const bundle = await build({
  configFile: false, logLevel: "error",
  plugins: [{
    name: "conversation-search-fixture", enforce: "pre",
    resolveId(id) {
      if (id === "search-fixture" || id === "./api") return "\0" + id;
    },
    load(id) {
      if (id === "\0search-fixture") return entry;
      if (id === "\0./api") return api;
    },
  }],
  build: { write: false, minify: false, rolldownOptions: { input: "search-fixture" } },
});
const script = bundle.output.find(item => item.type === "chunk" && item.isEntry);
const browser = await playwright.chromium.launch({ executablePath: process.env.CHROMIUM_PATH });
try {
  const page = await browser.newPage();
  await page.setContent('<div id="root"></div>');
  await page.addScriptTag({ type: "module", content: script.code });
  const input = page.getByRole("searchbox");
  await input.fill("jade");
  await page.getByText("Cobalt").waitFor();
  await input.fill("jade 421");
  await page.waitForFunction(() => Boolean(window.finishSearch));
  await input.press("Enter");
  assert.deepEqual(await page.evaluate(() => window.opened), []);
  assert.equal(await page.locator(".search-row").count(), 0);
  await page.evaluate(() => window.finishSearch());
  await page.getByText("Birch").waitFor();
  await input.press("ArrowDown");
  await input.press("Enter");
  assert.deepEqual(await page.evaluate(() => window.opened), [["tree", "tree-hit"]]);
  console.log("Only a result for the current query opened.");
} finally {
  await browser.close();
}
