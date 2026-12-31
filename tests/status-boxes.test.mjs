import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  DONE_MS, FAILED_MS, MAX_BLOCKS, MAX_LIVE_BOXES, QUIET_MS,
  briefText, isStatusLanguage, liveStatusBoxes, parseStatusBox, sparkPath, timerText,
} from "../src/status-boxes.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const T = 1_800_000_000_000;
const fence = (value) => "```status\n" + (typeof value === "string" ? value : JSON.stringify(value)) + "\n```";
const message = (sender, ts, text) => ({ id: `${sender}-${ts}`, sender, kind: "message", ts, text });

test("a status fence is read into the blocks the app can draw", () => {
  assert.ok(isStatusLanguage("status") && isStatusLanguage("StatusBox") && !isStatusLanguage("json") && !isStatusLanguage(undefined));
  const parsed = parseStatusBox(JSON.stringify({
    title: "Windows installer",
    blocks: [
      { type: "bar", label: "Compile", percent: "72%", note: "linking" },
      { type: "bar", label: "Upload", percent: 140 },
      { type: "bar", label: "Sign" },
      { type: "timer", label: "Time left", left: "10 min" },
      { type: "timer", until: "2027-01-15T08:00:10Z" },
      { type: "timer", since: "2 min" },
      { type: "steps", items: ["Fetch", { text: "Build", state: "doing" }, { text: "", state: "done" }, { text: "Ship", state: "nonsense" }] },
      { type: "stats", items: [{ label: "Tests", value: 1576 }, { label: "", value: "x" }] },
    ],
  }), T);
  assert.ok(parsed.ok);
  const { box } = parsed;
  assert.deepEqual([box.id, box.title, box.state, box.close], ["windows-installer", "Windows installer", "running", false]);
  assert.deepEqual(box.blocks[0], { type: "bar", label: "Compile", percent: 72, note: "linking" });
  assert.equal(box.blocks[1].percent, 100);
  assert.equal(box.blocks[2].percent, null);
  assert.deepEqual(box.blocks[3], { type: "timer", label: "Time left", endsAt: T + 600_000, startedAt: null });
  assert.equal(box.blocks[4].endsAt, Date.parse("2027-01-15T08:00:10Z"));
  assert.deepEqual(box.blocks[5], { type: "timer", label: "", endsAt: null, startedAt: T - 120_000 });
  assert.deepEqual(box.blocks[6].items, [{ text: "Fetch", state: "todo" }, { text: "Build", state: "doing" }, { text: "Ship", state: "todo" }]);
  assert.deepEqual(box.blocks[7].items, [{ label: "Tests", value: "1576" }]);
});

test("what cannot be drawn is left out, and only declared blocks exist", () => {
  const parsed = parseStatusBox(JSON.stringify({
    id: "My Box!",
    state: "done",
    blocks: [
      { type: "html", html: "<script>alert(1)</script>" },
      { type: "spark", values: [1] },
      { type: "spark", label: "Memory", values: [41, "x", 44, 52] },
      { type: "buttons", items: [{ label: "Stop it", say: "Stop the build" }, { label: "No text" }] },
      { type: "text", text: "a".repeat(500) },
      "bar", null,
    ],
  }), T);
  assert.ok(parsed.ok);
  assert.deepEqual([parsed.box.id, parsed.box.title, parsed.box.state], ["my-box", "my-box", "done"]);
  assert.deepEqual(parsed.box.blocks.map((block) => block.type), ["spark", "buttons", "text"]);
  assert.deepEqual(parsed.box.blocks[0].values, [41, 44, 52]);
  assert.deepEqual(parsed.box.blocks[1].items, [{ label: "Stop it", say: "Stop the build" }]);
  assert.equal(parsed.box.blocks[2].text.length, 240);
  const many = parseStatusBox(JSON.stringify({ title: "Many", blocks: Array.from({ length: 30 }, () => ({ type: "text", text: "x" })) }), T);
  assert.equal(many.box.blocks.length, MAX_BLOCKS);

  for (const bad of ["not json", "[1]", "{}", JSON.stringify({ blocks: [{ type: "text", text: "no name" }] }), JSON.stringify({ title: "x".repeat(9000) })]) {
    assert.equal(parseStatusBox(bad, T).ok, false, bad.slice(0, 30));
  }
  assert.deepEqual(parseStatusBox('{"id":"build","close":true}', T).box, { id: "build", title: "build", state: "running", close: true, blocks: [] });
});

test("the dock holds each sender's newest box until it is closed, finished or forgotten", () => {
  const bar = (percent, extra = {}) => fence({ id: "build", title: "Build", blocks: [{ type: "bar", percent }], ...extra });
  const events = [
    message("claude", T, `Starting.\n\n${bar(10)}`),
    message("gpt", T + 1_000, bar(50)),
    message("claude", T + 2_000, `${bar(40)}\n\nStill going.`),
    message("human", T + 3_000, "```json\n{\"title\":\"not a status fence\"}\n```"),
    message("gemini", T + 4_000, "```status\n{\"title\":\"never closed\"}"),
    { ...message("consilium", T + 5_000, fence({ title: "From a note" })), kind: "system" },
  ];
  const live = liveStatusBoxes(events, T + 6_000, (sender) => sender.toUpperCase());
  assert.deepEqual(live.map((item) => [item.key, item.by, item.at, item.box.blocks[0].percent]), [["gpt:build", "GPT", T + 1_000, 50], ["claude:build", "CLAUDE", T + 2_000, 40]]);

  // Quiet for too long: its writer has forgotten it.
  assert.deepEqual(liveStatusBoxes(events, T + 2_000 + QUIET_MS, String).map((item) => item.key), []);
  // Finished boxes linger, a failure for longer; a closed one goes at once.
  const done = [...events, message("claude", T + 10_000, bar(100, { state: "done" })), message("gpt", T + 10_000, bar(60, { state: "failed" }))];
  assert.deepEqual(liveStatusBoxes(done, T + 10_000 + DONE_MS - 1, String).map((item) => item.box.state), ["done", "failed"]);
  assert.deepEqual(liveStatusBoxes(done, T + 10_000 + DONE_MS, String).map((item) => item.key), ["gpt:build"]);
  assert.deepEqual(liveStatusBoxes(done, T + 10_000 + FAILED_MS, String), []);
  assert.deepEqual(liveStatusBoxes([...events, message("claude", T + 9_000, fence({ id: "build", close: true }))], T + 9_500, String).map((item) => item.key), ["gpt:build"]);

  const crowd = Array.from({ length: 6 }, (_, index) => message("claude", T + index, fence({ title: `Box ${index}` })));
  assert.deepEqual(liveStatusBoxes(crowd, T + 100, String).map((item) => item.box.title), ["Box 3", "Box 4", "Box 5"].slice(-MAX_LIVE_BOXES));
});

test("timers, sparklines and the one-line summary", () => {
  assert.equal(timerText({ endsAt: T + 754_000, startedAt: null }, T), "12 min left");
  assert.equal(timerText({ endsAt: T + 125_000, startedAt: null }, T), "2 min 5 s left");
  assert.equal(timerText({ endsAt: T + 45_000, startedAt: null }, T), "45 s left");
  assert.equal(timerText({ endsAt: T + 3_900_000, startedAt: null }, T), "1 h 5 min left");
  assert.equal(timerText({ endsAt: T - 1, startedAt: null }, T), "Time is up");
  assert.equal(timerText({ endsAt: null, startedAt: T - 90_000 }, T), "1 min 30 s");
  assert.equal(sparkPath([0, 10, 5], 200, 20), "M0.0 20.0 L100.0 0.0 L200.0 10.0");
  assert.equal(sparkPath([3, 3], 100, 10), "M0.0 10.0 L100.0 10.0");

  const box = (state, blocks) => ({ id: "x", title: "X", state, close: false, blocks });
  assert.equal(briefText(box("running", [{ type: "text", text: "hi" }, { type: "bar", label: "", percent: 72.9, note: "" }]), T), "72%");
  assert.equal(briefText(box("running", [{ type: "timer", label: "", endsAt: T + 60_000, startedAt: null }]), T), "1 min left");
  assert.equal(briefText(box("running", []), T), "Running");
  assert.equal(briefText(box("done", []), T), "Done");
  assert.equal(briefText(box("failed", []), T), "Failed");
});

test("the dock sits centred over the chat column, and the app draws a status fence as a box", () => {
  const app = read("../src/App.tsx");
  const css = read("../src/status-box.css");
  const surface = read("../src/live-progress.css");
  const column = app.indexOf('<section className="chat-column"');
  const dock = app.indexOf("<StatusDock ");
  assert.ok(column > 0 && dock > column && dock < app.indexOf('<section className="messages"', column), "the dock is the chat column's first child");
  assert.equal(app.split("<StatusDock ").length, 2);
  assert.ok(app.indexOf("isStatusLanguage(fence.lang)) return <StatusBoxCard") < app.indexOf("isMaterialLanguage(fence.lang)) return <MaterialCard"));
  assert.match(css, /\.chat-column \{ position: relative; \}/);
  assert.match(css, /\.status-dock \{[^}]*position: absolute;[^}]*left: 50%;[^}]*transform: translateX\(-50%\);[^}]*align-items: center;/);
  assert.doesNotMatch(surface.slice(0, surface.indexOf("}")), /position: fixed|right:|top:/, "the surface no longer pins itself to the window's corner");

  const box = read("../src/StatusBox.tsx");
  assert.ok(box.includes("{LIVE_PROGRESS_BOX && <LiveProgress />}"), "Consilium's own list is drawn in the dock, behind its switch");
  assert.doesNotMatch(box, /dangerouslySetInnerHTML|innerHTML|<iframe/, "a box is drawn from its blocks, never from markup the writer sent");
  const progress = read("../src/LiveProgress.tsx");
  // The owner had Consilium's own list taken out of the chat (twice). Its data stays on for the
  // windows AIs make, which read it through the bridge.
  assert.match(progress, /export const LIVE_PROGRESS_BOX: boolean = false;/);
  assert.match(progress, /export const LIVE_PROGRESS_FEEDS: boolean = true;/);
  assert.ok(progress.includes("if (!IN_APP || !LIVE_PROGRESS_FEEDS || !conversation) return;"),
    "the command feed requires the native app and an active conversation");
  assert.ok(progress.includes("if (!LIVE_PROGRESS_FEEDS) return;"));
  assert.ok(read("../src/App.tsx").includes("running: () => runningForWindow(liveProgress.getSnapshot()"), "an AI-made window still gets the list");
});
