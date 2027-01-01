// Browser check with real card rendering and an in-memory Aurelia link.
// Run with Playwright and Chromium installed. CHROMIUM_PATH overrides the default executable.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-hud-"));
const server = await createServer({
  cacheDir, optimizeDeps: { noDiscovery: true, include: ["mermaid", "react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "card-hud-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { aureliaLink } from "./SceneChip";
        import "./styles.css";
        window.sent = []; window.actions = [];
        Object.assign(aureliaLink, {
          ready: () => true, hudOpen: () => true, attach: port => window.port = port,
          send: packet => { window.sent.push(packet); return true; },
        });
        const { WidgetCard, useWidgetHub } = await import("./WidgetCard");
        const card = (widget_id, type, data, version = 1) => JSON.stringify({
          widget_id, type, version, title: "Trip", source_run_id: "task-1", lifecycle_state: "ready", data,
        });
        const form = card("address", "form", { fields: [{ id: "town", label: "City" }, { id: "road", label: "Street" }] });
        const events = [{ id: "event", conversation: "trip", kind: "message", sender: "AI", text: "Trip", ts: 10 }];
        function Fixture({ version }) {
          useWidgetHub(events, payload => window.actions.push(payload));
          const diagram = card("flow", "diagram", { code: "graph TD; A[Pack bag]-->|done|B[Leave home]; B --> C[Board train];" }, version);
          return <><WidgetCard source={form} at={10} by="AI"/><WidgetCard source={diagram} at={10} by="AI"/></>;
        }
        function ModelFixture({ version }) {
          const model = card("globe", "model", { note: "private geometry", parts: [
            { name: "private part", shape: "sphere", radius: 1, pattern: "stripes", color: "#e04966" },
          ] }, version);
          const fence = String.fromCharCode(96).repeat(3);
          useWidgetHub([{ ...events[0], text: [fence + "widget", model, fence].join("\\n") }], payload => window.actions.push(payload));
          return <WidgetCard source={model} at={10} by="AI"/>;
        }
        const root = createRoot(document.getElementById("root"));
        window.showVersion = version => root.render(<Fixture version={version}/>);
        window.showModel = version => root.render(<ModelFixture version={version}/>);
        window.showVersion(1);
      `;
    },
  }],
});

let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ viewport: { width: 980, height: 760 }, reducedMotion: "reduce" });
  const errors = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`, { waitUntil: "commit" });

  await page.getByText("Show on HUD").click({ timeout: 100_000 });
  await page.getByLabel("City").fill("private text");
  await page.waitForFunction(() => sent.some(x => x.type === "SYNC_FOCUS" && x.focus_key === "town" && x.active));
  await page.getByLabel("Street").hover();
  await page.waitForFunction(() => sent.some(x => x.type === "SYNC_FOCUS" && x.focus_key === "road" && x.active));
  await page.evaluate(() => port.receive({ type: "SYNC_FOCUS", storyline_id: sent[0].storyline_id, source_window: "address", focus_key: "road", active: true }));
  const lit = page.locator("[data-hud-focus=true]");
  assert.equal(await lit.innerText(), "Street");
  assert.equal(await page.evaluate(() => document.activeElement.value), "private text");
  assert.ok(!JSON.stringify(await page.evaluate(() => sent)).includes("private text"));
  await page.evaluate(() => port.receive({ type: "WINDOW_CLOSED", storyline_id: sent[0].storyline_id, window_id: "address" }));
  await lit.waitFor({ state: "detached" });

  const snapshot = page.getByText("Send snapshot to HUD");
  await snapshot.click({ timeout: 100_000 });
  await page.getByText("Snapshot sent · v1").waitFor();
  const pictures = () => page.evaluate(() => sent.filter(frame => frame.windows?.[0].component === "image_canvas"));
  const [first] = await pictures();
  assert.ok(!JSON.stringify(first).includes("Pack bag"));
  assert.ok(first.windows[0].payload.image.startsWith("data:image/png;base64,"));
  const nonBlank = (id) => page.evaluate(async (id) => {
    const image = new Image();
    image.src = sent.find(frame => frame.windows?.[0].id === id).windows[0].payload.image;
    await image.decode();
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0, 100, 100);
    const { data } = context.getImageData(0, 0, 100, 100);
    return image.width > 0 && image.height > 0 && new Set(new Uint32Array(data.buffer)).size > 10;
  }, id);
  assert.ok(await nonBlank("flow"), "a non-blank PNG decodes in the browser");
  await page.evaluate(() => showVersion(2));
  await snapshot.waitFor();
  assert.equal((await pictures()).length, 1, "no auto-send for newer versions");
  await snapshot.click();
  await page.getByText("Snapshot sent · v2").waitFor();
  const [, second] = await pictures();
  assert.equal(second.storyline_id, first.storyline_id);
  assert.equal(second.windows[0].version, 2);
  await page.evaluate(storyline_id => port.receive({ type: "WINDOW_CLOSED", storyline_id, window_id: "flow" }), second.storyline_id);
  await snapshot.waitFor();
  await page.evaluate(() => showModel(1));
  const model = page.locator('[data-genui-type="model"]');
  const modelButton = model.getByText("Send snapshot to HUD");
  await modelButton.waitFor({ timeout: 100_000 });
  await model.locator('input[type="file"]').setInputFiles({
    name: "personal.png", mimeType: "image/png", buffer: Buffer.from(first.windows[0].payload.image.split(",")[1], "base64"),
  });
  await model.getByText("Remove the skin image to send a HUD snapshot.").waitFor();
  assert.equal(await modelButton.count(), 0);
  assert.equal((await pictures()).length, 2, "rendering or applying a skin sends nothing");
  await model.getByText("Remove skin image").click();
  await modelButton.click();
  await model.getByText("Snapshot sent · v1").waitFor();
  const [, , still] = await pictures();
  assert.equal(still.windows[0].payload.caption, "Model snapshot · v1");
  assert.doesNotMatch(JSON.stringify(still), /private part|private geometry|personal.png/);
  assert.ok(await nonBlank("globe"), "the WebGL model rendered into the PNG");
  await page.evaluate(() => showModel(2));
  await modelButton.waitFor();
  assert.equal((await pictures()).length, 3, "a new model version requires a new click");
  assert.deepEqual(await page.evaluate(() => actions), []);
  assert.deepEqual(errors, []);
  console.log("Card HUD focus and snapshot checks passed.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
