import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { AWAY_MS, awaySince, awayText, catchUpScene, chatLines, createPresence, hasNews, headline } from "../src/catch-up.mjs";
import { parseScene, toWire } from "../src/scene.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const chat = (over = {}) => ({ conversation: "c1", title: "Site", latest: 1_000, replies: 2, by: ["claude"], missions: [], commands: 0, failed: [], failed_total: 0, cut_off: [], errors: 0, newest: null, ...over });
const found = (over = {}) => ({ since: 0, until: 7_200_000, chats: [], more: 0, tasks: [], tasks_total: 0, unread: 0, ...over });
const nameOf = (id) => id.toUpperCase();

test("only a real absence is told, and a first start is not one", () => {
  const now = 10 * AWAY_MS;
  assert.equal(awaySince(null, now), null);
  assert.equal(awaySince("nonsense", now), null);
  assert.equal(awaySince(String(now - AWAY_MS + 1), now), null);
  assert.equal(awaySince(String(now - AWAY_MS), now), now - AWAY_MS);
  assert.equal(awaySince(String(now + 5_000), now), null, "a clock set back is not an absence");
  assert.deepEqual([awayText(20 * 60_000), awayText(60 * 60_000), awayText(72 * 3_600_000)], ["20 minutes", "1 hour", "3 days"]);
});

test("an absence is told once, and one nobody opened is carried on", () => {
  let saved = null;
  const presence = createPresence({ read: () => saved, write: (now) => { saved = String(now); } });
  const start = 1_000_000_000;
  assert.equal(presence.here(start), null, "the first start ever");
  assert.equal(presence.here(start + 60_000), null);
  const left = start + 60_000;
  const back = left + 3 * AWAY_MS;
  assert.equal(presence.here(back), left);
  assert.equal(presence.here(back + 10), null, "the next pointer move says nothing new");
  assert.equal(presence.here(back + 2 * AWAY_MS), left, "still unopened, so it covers both");
  presence.told();
  const again = back + 2 * AWAY_MS;
  assert.equal(presence.here(again + AWAY_MS), again);
});

test("what went wrong is said before what went well, and unread chats are never silence", () => {
  const bad = chat({ missions: [{ state: "gaps", goal: "Ship it", report: { gaps: ["No check ran"] } }], commands: 3, failed: ["npm test"], failed_total: 1 });
  assert.deepEqual(chatLines(bad, nameOf).map((line) => line.text), [
    "Mission ended with something missing: Ship it (No check ran)", "1 command failed and not solved since: npm test", "2 messages from CLAUDE",
  ]);
  assert.equal(headline(found({ chats: [bad], tasks_total: 2 }), 1), "1 mission ended with something missing, 1 command needs a look, 2 tasks done, 1 waiting for you.");
  assert.equal(headline(found({ chats: [chat()] }), 0), "1 conversation moved on.");
  assert.equal(headline(found(), 0), "Nothing happened while you were away.");
  assert.equal(hasNews(found()), false);
  assert.equal(hasNews(found({ unread: 1 })), true);
  assert.match(headline(found({ unread: 1 }), 0), /couldn't be read/);
});

test("the briefing is a scene Aurelia's contract accepts, whatever the chats are called", () => {
  const wild = chat({ title: `Odd\u0007 ${"x".repeat(400)}`, cut_off: ["rm -r build\n"] });
  for (const news of [found({ chats: [wild, ...Array.from({ length: 11 }, () => chat())] }), found({ tasks_total: 1, tasks: ["a"] })]) {
    const parsed = parseScene(JSON.stringify(toWire(catchUpScene(news, 2, nameOf), "consilium")));
    assert.ok(parsed.ok, parsed.error);
  }
  const scene = catchUpScene(found({ chats: [wild] }), 0, nameOf);
  assert.equal(scene.windows[0].payload.events[0].severity, "critical");
  assert.equal(scene.briefing.beats[1].focus_key, scene.windows[0].payload.events[0].id);
});

test("nothing opens by itself, and the records are read without an AI", () => {
  const app = read("src/App.tsx");
  assert.match(app, /<CatchUpButton offer=\{catchUp\.offer\}/);
  // A window left in front while the person walks off keeps the focus: only input counts.
  assert.doesNotMatch(read("src/CatchUp.tsx"), /hasFocus|setInterval/);
  assert.doesNotMatch(read("src/CatchUp.tsx"), /api\.(send|ask|post)/);
  assert.match(read("src-tauri/src/lib.rs"), /\bcatch_up_since,/);
});
