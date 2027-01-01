// Focused browser regression with real chat, dock and HUD components and no live AI.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const cacheDir = await mkdtemp(join(tmpdir(), "consilium-widget-reply-"));
const server = await createServer({
  cacheDir, optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime", "react/jsx-runtime"] },
  logLevel: "error", server: { host: "127.0.0.1", port: 0, strictPort: false, hmr: false },
  plugins: [{
    name: "widget-reply-fixture", enforce: "pre",
    transform(_, id) {
      if (!id.replaceAll("\\", "/").endsWith("/src/main.tsx")) return;
      return `
        import React from "react";
        import { createRoot } from "react-dom/client";
        import { api } from "./api";
        import { aureliaLink } from "./SceneChip";
        import { widgetReply } from "./widget-reply.mjs";
        import { actionLine, indexWidgets } from "./genui.mjs";
        import "./styles.css";
        window.actions = [];
        window.frames = [];
        Object.assign(aureliaLink, {
          ready: () => true, hudOpen: () => true, attach: port => window.port = port,
          send: packet => { window.frames.push(packet); return true; },
        });
        const { AwayCard, WidgetCard, useWidgetHub } = await import("./WidgetCard");
        const source = JSON.stringify({ widget_id: "place", version: 1, type: "form", title: "Trip", lifecycle_state: "ready",
          source_run_id: "task-1", data: { fields: [{ id: "city", label: "City" }], submit_label: "Send city" } });
        const fence = String.fromCharCode(96).repeat(3);
        const event = { id: "first", sender: "gpt", conversation: "trip", ts: 1, seq: 1, kind: "message",
          text: [fence + "widget", source, fence].join("\\n") };
        const events = [event], other = [{ ...event, conversation: "other", id: "elsewhere", sender: "claude" }];
        window.saved = events;
        window.off = ["gpt"];
        Object.assign(api, {
          getCouncil: async () => ({ members: ["gpt", "claude"] }),
          switchedOff: async chat => chat === "trip" ? window.off : [],
          load: async chat => chat === "trip" ? window.saved : other,
        });
        function Fixture({ dock }) {
          useWidgetHub(dock ? other : events, async (event, widget, author, conversation) => {
            const { action, to } = await widgetReply(api, conversation, widget, event, author, ["gpt", "claude"]);
            window.actions.push({ conversation, to, line: actionLine(action) });
          });
          return dock ? <AwayCard conversation="trip" id="place" index={indexWidgets(events)} />
            : <WidgetCard source={source} eventId="first" by="GPT" at={1} />;
        }
        const root = createRoot(document.getElementById("root"));
        window.show = dock => root.render(<Fixture dock={dock} />);
        window.show(false);
      `;
    },
  }],
});

let browser;
try {
  await server.listen();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  const page = await browser.newPage({ reducedMotion: "reduce" });
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`, { waitUntil: "commit" });
  const city = page.getByLabel("City");
  const submit = page.getByRole("button", { name: "Send city" });
  const sent = () => page.evaluate(() => window.actions);
  await city.fill("private", { timeout: 100_000 });
  await submit.click();
  await page.getByRole("status").filter({ hasText: /AI that posted this card is unavailable/ }).waitFor();
  assert.deepEqual(await sent(), []);
  assert.equal(await city.inputValue(), "private");

  await page.getByText("Show on HUD").click();
  await page.evaluate(() => window.port.receive({ type: "USER_ACTION", storyline_id: window.frames.find(p => p.type === "SCENE_SPAWN").storyline_id,
    source_window: "place", version: 1, action_id: "submit", payload: { values: { city: "Rome" } } }));
  await page.getByRole("status").filter({ hasText: /HUD was not sent.*unavailable/ }).waitFor();
  assert.deepEqual(await sent(), []);

  await page.evaluate(() => window.show(true));
  await page.getByText("Show on HUD").waitFor({state: "detached"});
  await city.fill("@all London");
  await submit.click();
  await page.getByRole("status").filter({ hasText: /AI that posted this card is unavailable/ }).waitFor();
  await page.evaluate(() => { window.off = []; });
  await submit.click();
  await page.getByRole("status").filter({ hasText: /Sent to gpt/ }).waitFor();
  const [reply] = await sent();
  assert.equal(reply.conversation, "trip");
  assert.deepEqual(reply.to, ["gpt"]);
  assert.deepEqual(reply.line.match(/@[\w-]+/g), ["@gpt"]);
  assert.deepEqual(errors, []);
  console.log("Chat and HUD refused unavailable authors. The dock retried in the original chat.");
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
