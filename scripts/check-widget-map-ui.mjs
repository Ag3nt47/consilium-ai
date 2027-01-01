// Run with Playwright and Chromium installed. Intercept all remote requests locally.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-widget-map-"));
const server = await createServer({
  cacheDir, optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "widget-map-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { api } from "./api";
        import { WidgetCard } from "./WidgetCard";
        import "./styles.css";
        window.opened = [];
        api.openExternalUrl = async url => window.opened.push(url);
        const root = createRoot(document.getElementById("root"));
        window.showMap = latitude => {
          const source = JSON.stringify({
            widget_id: "trail", type: "map", version: 1, title: "Trail", lifecycle_state: "ready",
            source_run_id: "task-1", data: { latitude, longitude: 8, zoom: 9, label: "Private point" },
          });
          root.render(<WidgetCard source={source} by="AI" at={10}/>);
        };
        window.showMap(12);
      `;
    },
  }],
});

let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ viewport: { width: 320, height: 720 }, reducedMotion: "reduce" });
  const origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  const requests = [];
  await page.route("**/*", route => {
    const request = route.request();
    if (new URL(request.url()).origin === origin) return route.continue();
    requests.push(request);
    return route.fulfill({ contentType: "text/html", body: "<p>Map preview</p>" });
  });
  await page.goto(origin, { waitUntil: "commit" });
  const load = page.getByRole("button", { name: "Load live map" });
  const map = page.locator(".genui-map");
  await load.waitFor({ timeout: 60_000 });
  assert.match(await map.innerText(), /12, 8.*\n.*OpenStreetMap/);
  assert.ok(await map.evaluate(el => el.scrollWidth <= el.clientWidth));
  assert.equal(await page.locator("iframe").count(), 0);
  assert.equal(requests.length, 0);

  const preview = page.frameLocator(".genui-map iframe").getByText("Map preview");
  await load.press("Enter");
  await preview.waitFor();
  assert.equal(requests.length, 1);
  const url = new URL(requests[0].url());
  assert.equal(url.origin + url.pathname, "https://www.openstreetmap.org/export/embed.html");
  assert.equal(url.searchParams.get("marker"), "12,8");
  assert.equal(requests[0].headers().referer, undefined);
  assert.ok(!url.href.includes("Private"));
  await page.getByRole("button", { name: "Unload map" }).click();
  assert.equal(await page.locator("iframe").count(), 0);

  await load.click();
  await preview.waitFor();
  // Same widget ID and version, different private point.
  await page.evaluate(() => window.showMap(41));
  await map.getByText(/41, 8/).waitFor();
  await load.waitFor();
  assert.equal(await page.locator("iframe").count(), 0);
  assert.deepEqual(await page.evaluate(() => window.opened), []);
  await page.getByRole("button", { name: "Open in browser" }).click();
  assert.deepEqual(await page.evaluate(() => window.opened), ["https://www.openstreetmap.org/?mlat=41&mlon=8#map=9/41/8"]);
  assert.equal(requests.length, 2);
  console.log("Map card stayed offline until chosen, unloaded and required consent again after replacement.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
