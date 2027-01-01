// Full App, mocked desktop IPC, intercepted network. Run with Playwright and Chromium installed.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-card-workspace-"));
const server = await createServer({
  cacheDir,
  optimizeDeps: { include: ["react", "react-dom/client", "@tauri-apps/api/mocks"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "card-workspace-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
        import "./styles.css";
        localStorage.setItem("consilium.prefs", JSON.stringify({autoUpdate:false, bingWallpaper:false, effects:false}));
        mockWindows("main");
        const { demoApi } = await import("./demo");
        const chats = (await demoApi.list()).slice(0, 2).map((chat, i) => ({...chat, title:"Project " + i, workspace:"/fixture/" + i}));
        const fixture = window.fixture = { panes:[], files:[], chats };
        const link = {version:1, format:"link", title:"A site", content:"https://example.org/article"};
        const map = {widget_id:"point", type:"map", version:1, title:"Map", lifecycle_state:"ready",
          source_run_id:"test", data:{latitude:0.0000001, longitude:-2.5, zoom:10, label:"Private point"}};
        const fence = String.fromCharCode(96).repeat(3);
        const event = (id, seq, kind, payload) => ({id:"card-" + seq, seq, ts:Date.now(), conversation:id,
          sender:"gpt", kind:"message", text:fence + kind + "\\n" + JSON.stringify(payload) + "\\n" + fence,
          requests:[], to:[], add_ai:[]});
        mockIPC(async (command, args) => {
          if (command.startsWith("project_workspace_")) fixture.files.push(command);
          switch (command) {
            case "agents_status": return demoApi.agents();
            case "agents_usage": return demoApi.usage();
            case "get_council": return demoApi.getCouncil();
            case "list_conversations": return chats;
            case "load_conversation": return args.id === chats[0].id ?
              [event(args.id, 1, "widget", map), event(args.id, 2, "material", link)] : [];
            case "get_conversation_sync_status": return {};
            case "missions": return demoApi.missions(args.id);
            case "chat_stop_state": return demoApi.stopState(args.id);
            case "tasks_get": return {tasks:[], next:1};
            case "archived_models": case "running_commands": case "project_versions": case "ci_status":
            case "switched_off": case "inbox_replay_result": return [];
            case "update_download_status": return demoApi.updateDownloadStatus();
            case "web_pane_place": if (args.place) fixture.panes.push(args.pane); return true;
            default: return null;
          }
        }, {shouldMockEvents:true});
        const { default: App } = await import("./App");
        createRoot(document.getElementById("root")).render(<App/>);
      `;
    },
  }],
});

let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ viewport: { width: 1440, height: 920 }, reducedMotion: "reduce" });
  const origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  const requests = [], errors = [];
  page.on("pageerror", error => errors.push(String(error)));
  await page.route("**/*", route => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    requests.push(route.request().url());
    return route.abort();
  });
  await page.goto(origin, { waitUntil: "commit" });
  const button = name => page.getByRole("button", { name, exact:true });
  const live = page.locator(".material-card").getByRole("button", { name:"Load live" });
  await live.waitFor({timeout:120_000});
  await button("Load live map").first().waitFor();
  assert.equal(await page.locator("iframe[src]").count(), 0);
  assert.deepEqual(await page.evaluate(() => window.fixture.panes), []);
  await button("Open window").click();
  await page.locator(".material-window").getByRole("button", { name:"Load live" }).click();
  await page.waitForFunction(() => window.fixture.panes.includes("https://example.org/article"));
  assert.equal(await page.locator(".material-window").count(), 0);
  await live.click();
  assert.equal(await page.locator(".project-workspace-pane").count(), 1);
  await button("Load live map").first().click();
  await page.waitForFunction(() => window.fixture.panes.some(url => url.startsWith("https://www.openstreetmap.org/")));
  const pane = new URL(await page.evaluate(() => window.fixture.panes.find(url => url.includes("openstreetmap"))));
  assert.equal(pane.searchParams.get("marker"), "0,-2.5");
  assert.ok(!pane.href.includes("Private"));
  assert.equal(await page.locator("iframe[src]").count(), 0);
  await page.locator(".chat-select-btn").click();
  await page.locator(".chat-select-list .conv").nth(1).click();
  await page.locator(".chat-select-current").getByText("Project 1").waitFor();
  await page.locator(".project-workspace").waitFor({state:"detached"});
  const layouts = await page.evaluate(() => window.fixture.chats.map(({id}) =>
    JSON.parse(localStorage.getItem("consilium.project-workspace.v1." + id) || "{}").panes?.map(p => p.path) ?? []));
  assert.deepEqual(layouts, [["https://example.org/article", "map:0,-2.5,10"], []]);
  assert.deepEqual(await page.evaluate(() => window.fixture.files), []);
  assert.deepEqual(requests, []);
  assert.deepEqual(errors, []);
  console.log("Link previews and consented maps used separate web panes only in their conversation.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive:true, force:true });
}
