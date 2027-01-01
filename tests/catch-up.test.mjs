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

test("a manual HUD briefing and a real absence can both cover 24 hours", () => {
  const day = found({ until: 86_400_000, chats: [chat()] });
  const manual = catchUpScene(day, 0, nameOf, "day");
  const away = catchUpScene(day, 0, nameOf, "absence");
  assert.equal(manual.title, "The last 24 hours");
  assert.equal(manual.windows[0].title, manual.title);
  assert.match(manual.briefing.beats[0].say, /in the last 24 hours\. 1 conversation moved on\./);
  assert.doesNotMatch(manual.briefing.beats[0].say, /away/i);
  assert.equal(away.title, "While you were away");
  assert.match(away.briefing.beats[0].say, /^You were away for 24 hours\./);
  assert.deepEqual(away.windows[0].payload, manual.windows[0].payload);
  assert.ok(parseScene(JSON.stringify(toWire(manual, "consilium"))).ok);
});

test("nothing opens by itself, and the records are read without an AI", () => {
  const app = read("src/App.tsx");
  assert.match(app, /<CatchUpButton offer=\{catchUp\.offer\}/);
  // A window left in front while the person walks off keeps the focus: only input counts.
  assert.doesNotMatch(read("src/CatchUp.tsx"), /hasFocus|setInterval/);
  assert.doesNotMatch(read("src/CatchUp.tsx"), /api\.(send|ask|post)/);
  assert.match(read("src-tauri/src/lib.rs"), /\bcatch_up_since,/);
});

test("finished work cannot hide a failure or a warning in the briefing", () => {
  const mixed = chat({
    title: "🌍".repeat(200),
    missions: [{ state: "finished", goal: "Render" }, { state: "gaps", goal: "Proof" }],
    commands: 3, failed: ["npm test"], failed_total: 1, errors: 2,
  });
  const lines = chatLines(mixed, nameOf);
  assert.deepEqual(lines.map(({ tone }) => tone), ["warn", "bad", "warn", "good", "muted"]);
  const news = found({ chats: [mixed] });
  assert.equal(headline(news, 0), "1 mission ended with something missing, 1 command needs a look, 2 answers ended in an error, 1 mission finished.");
  const scene = catchUpScene(news, 0, nameOf);
  const [event] = scene.windows[0].payload.events;
  assert.equal(event.severity, "critical");
  assert.match(event.label, /npm test/);
  assert.match(scene.briefing.beats[1].say, /npm test/);
  assert.ok(parseScene(JSON.stringify(toWire(scene, "consilium"))).ok);
  assert.equal(headline(found({ chats: [chat({ errors: 1 })] }), 0), "1 answer ended in an error.");
});

test("the HUD selects critical updates before limiting the timeline and counts omitted conversations", () => {
  const chats = [
    ...Array.from({ length: 9 }, (_, i) => chat({ title: `Done ${i}`, missions: [{ state: "finished", goal: "Update" }] })),
    chat({ title: "Warning", errors: 1 }),
    chat({ title: "Interrupted", cut_off: ["compile"] }),
    chat({ title: "Failed", failed_total: 1, failed: ["test"] }),
  ];
  const before = structuredClone(chats);
  let lookups = 0;
  const scene = catchUpScene(found({ chats, more: 3, unread: 2 }), 1, (id) => { lookups++; return nameOf(id); });
  assert.deepEqual(chats, before, "the HUD does not reorder the panel");
  assert.equal(lookups, 12, "each sender is looked up only once per chat");
  const events = scene.windows[0].payload.events;
  assert.equal(events.length, 8);
  assert.deepEqual(events.map(({ label }) => label.split(":")[0]), ["Interrupted", "Failed", "Warning", "Done 0", "Done 1", "Done 2", "Done 3", "Done 4"]);
  assert.deepEqual(events.slice(0, 4).map(({ severity }) => severity), ["critical", "critical", "warning", "info"]);
  assert.match(scene.briefing.beats[0].say, /leaves out 7 conversations/);
  assert.match(scene.briefing.beats[0].say, /2 conversations couldn't be read/);
  for (const [i, event] of events.entries()) {
    assert.equal(scene.briefing.beats[i + 1].focus_key, event.id);
    assert.equal(scene.briefing.beats[i + 1].say, event.label);
  }
  assert.ok(parseScene(JSON.stringify(toWire(scene, "consilium"))).ok);
});
