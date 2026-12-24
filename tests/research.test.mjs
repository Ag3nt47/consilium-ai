import test from "node:test";
import assert from "node:assert/strict";
import {
  FORMATS, MAX_AT_START, MAX_ROUTINES, MAX_TOPIC, RESEARCH_KEY, SCHEDULES, blockedReason, dueRoutines, lastRunWords,
  loadRoutines, localDay, markRun, normalizeJob, researchMessage, saveRoutines, upsertRoutine,
} from "../src/research.mjs";

const store = (initial) => {
  const data = new Map(initial ? [[RESEARCH_KEY, initial]] : []);
  return { getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v) };
};
const agents = [
  { id: "claude", name: "Claude", member: true, available: true },
  { id: "qwen", name: "Qwen", member: true, available: true },
  { id: "gemini", name: "Gemini", member: false, available: true },
  { id: "grok", name: "Grok", member: true, available: false },
];
const conversations = [{ id: "c1" }, { id: "c2" }];
const job = (over = {}) => normalizeJob({ id: "r1", agent: "claude", conversation: "c1", topic: "Check the dependencies for known flaws", schedule: "daily", ...over }).job;

test("a job needs a topic, an AI and a conversation; nothing else is guessed", () => {
  assert.match(normalizeJob({ agent: "claude", conversation: "c1", topic: "  " }).error, /what to find out/);
  assert.match(normalizeJob({ agent: "", conversation: "c1", topic: "Find it" }).error, /Choose an AI/);
  assert.match(normalizeJob({ agent: "claude", conversation: "", topic: "Find it" }).error, /conversation/);
  assert.match(normalizeJob({ agent: "claude", conversation: "c1", topic: "x".repeat(MAX_TOPIC + 1) }).error, /under 2000/);
  const { job: made } = normalizeJob({ agent: " claude ", conversation: "c1", topic: " Line one\r\nline two\u0000 ", schedule: "hourly", format: "essay", project: "C:\\work\\app\n" });
  assert.deepEqual(
    { agent: made.agent, topic: made.topic, schedule: made.schedule, format: made.format, project: made.project, enabled: made.enabled },
    { agent: "claude", topic: "Line one\nline two", schedule: "once", format: "summary", project: "C:\\work\\app", enabled: true },
  );
  assert.deepEqual(normalizeJob(null).error, "Say what to find out.");
});

test("the message asks the AI to say what it understood, adjust, then do it", () => {
  const once = researchMessage(job({ schedule: "once", format: "compare", project: "~/code/app" }));
  assert.ok(once.startsWith("Research job\n\nCheck the dependencies for known flaws\n"), once);
  assert.match(once, /Project: ~\/code\/app/);
  assert.match(once, /comparison: the options side by side/);
  assert.match(once, /say in one or two lines what you understood and anything you are changing/);
  assert.match(once, /do not wait for a go-ahead/);
  assert.match(once, /where each finding comes from/);
  assert.doesNotMatch(once, /routine/i);
  const again = researchMessage(job(), { routine: true });
  assert.ok(again.startsWith("Research job (routine: every day)"), again);
  assert.match(again, /If nothing has changed since the last time/);
  assert.doesNotMatch(again, /Project:/);
  for (const format of FORMATS) assert.ok(researchMessage(job({ format: format.id })).includes(format.ask));
  assert.deepEqual(SCHEDULES.map((s) => s.id), ["once", "daily", "start"]);
});

test("routines are kept on this computer and damaged data is dropped whole", () => {
  const storage = store();
  assert.deepEqual(loadRoutines(storage), []);
  assert.ok(saveRoutines(storage, [job(), job({ id: "r2", schedule: "start" })]));
  assert.deepEqual(loadRoutines(storage).map((r) => `${r.id}:${r.schedule}`), ["r1:daily", "r2:start"]);
  assert.deepEqual(loadRoutines(store("{not json")), []);
  assert.deepEqual(loadRoutines(store('{"a":1}')), []);
  assert.deepEqual(loadRoutines(null), []);
  // A one-off, a routine without an id, a repeat and a broken entry are not routines.
  const mixed = JSON.stringify([job({ schedule: "once" }), { ...job(), id: "" }, job(), job(), { topic: "x" }, 7, null]);
  assert.deepEqual(loadRoutines(store(mixed)).map((r) => r.id), ["r1"]);
  const many = JSON.stringify(Array.from({ length: MAX_ROUTINES + 5 }, (_, n) => job({ id: `r${n}` })));
  assert.equal(loadRoutines(store(many)).length, MAX_ROUTINES);
  assert.equal(saveRoutines({ setItem() { throw new Error("full"); } }, [job()]), false);
});

test("a routine is added, replaced by id, and refused when the list is full", () => {
  const one = upsertRoutine([], job()).routines;
  assert.equal(one.length, 1);
  const changed = upsertRoutine(one, job({ topic: "Something else entirely" })).routines;
  assert.deepEqual(changed.map((r) => r.topic), ["Something else entirely"]);
  const full = Array.from({ length: MAX_ROUTINES }, (_, n) => job({ id: `r${n}` }));
  assert.match(upsertRoutine(full, job({ id: "new" })).error, /already 24 routines/);
  assert.equal(upsertRoutine(full, job({ id: "r3", topic: "Edited in place" })).routines.length, MAX_ROUTINES);
});

test("a daily routine is due once a day and a start routine once a start", () => {
  const now = { today: "2026-12-24", startId: "s1", agents, conversations };
  const list = [job(), job({ id: "r2", schedule: "start", agent: "qwen", conversation: "c2" })];
  assert.deepEqual(dueRoutines(list, now).map((r) => r.id), ["r1", "r2"]);
  let after = markRun(list, "r1", { ...now, now: 1000 });
  after = markRun(after, "r2", { ...now, now: 1001 });
  assert.deepEqual(dueRoutines(after, now), []);
  // The same day, a new start: only the every-start routine.
  assert.deepEqual(dueRoutines(after, { ...now, startId: "s2" }).map((r) => r.id), ["r2"]);
  // The next day, the same start (left open overnight): only the daily one.
  assert.deepEqual(dueRoutines(after, { ...now, today: "2026-12-25" }).map((r) => r.id), ["r1"]);
  assert.equal(lastRunWords(after[0], "2026-12-24"), "sent today");
  assert.equal(lastRunWords(after[0], "2026-12-25"), "last sent 2026-12-24");
  assert.equal(lastRunWords(list[0], "2026-12-24"), "not sent yet");
  assert.equal(localDay(new Date(2026, 0, 5, 23, 59)), "2026-01-05");
});

test("a routine that is off, or whose AI or conversation is gone, is never sent by itself", () => {
  const now = { today: "2026-12-24", startId: "s1", agents, conversations };
  assert.deepEqual(dueRoutines([job({ enabled: false })], now), []);
  assert.equal(blockedReason(job({ agent: "nobody" }), agents, conversations), "Its AI is no longer here.");
  assert.equal(blockedReason(job({ agent: "gemini" }), agents, conversations), "Gemini is not in the council.");
  assert.equal(blockedReason(job({ agent: "grok" }), agents, conversations), "Grok is not available on this computer.");
  assert.equal(blockedReason(job({ conversation: "gone" }), agents, conversations), "Its conversation was deleted.");
  assert.equal(blockedReason(job(), agents, conversations), "");
  for (const over of [{ agent: "nobody" }, { agent: "gemini" }, { agent: "grok" }, { conversation: "gone" }]) {
    assert.deepEqual(dueRoutines([job(over)], now), [], JSON.stringify(over));
  }
  // A blocked routine does not use up one of the places.
  const many = [job({ id: "blocked", agent: "nobody" }), ...Array.from({ length: MAX_AT_START + 3 }, (_, n) => job({ id: `r${n}` }))];
  const due = dueRoutines(many, now);
  assert.equal(due.length, MAX_AT_START);
  assert.ok(!due.some((r) => r.id === "blocked"));
});
