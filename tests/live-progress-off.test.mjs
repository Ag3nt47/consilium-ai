import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const box = read("../src/LiveProgress.tsx");
const app = read("../src/App.tsx");

// The owner asked for the box to wait for the workspace's AI-made boxes. When it comes back,
// set the switch to true and update the first test.
test("the live-progress box is switched off", () => {
  assert.match(box, /export const LIVE_PROGRESS_BOX: boolean = false;/);
});

test("the app draws the box only behind the switch", () => {
  assert.equal(app.split("<LiveProgress />").length, 2, "one place draws it");
  assert.ok(app.includes("{LIVE_PROGRESS_BOX && <LiveProgress />}"));
});

test("with the box off, nothing polls for running commands or follows PROGRESS lines", () => {
  const commands = box.slice(box.indexOf("export function useCommandProgress"), box.indexOf("export function useMessageProgress"));
  const messages = box.slice(box.indexOf("export function useMessageProgress"), box.indexOf("export function LiveProgress"));
  assert.ok(commands.indexOf("!LIVE_PROGRESS_BOX) return;") > 0 && commands.indexOf("!LIVE_PROGRESS_BOX) return;") < commands.indexOf("api.runningCommands()"));
  assert.ok(messages.indexOf("if (!LIVE_PROGRESS_BOX) return;") > 0 && messages.indexOf("if (!LIVE_PROGRESS_BOX) return;") < messages.indexOf("followMessages(liveProgress)"));
});
