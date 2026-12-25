import test from "node:test";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  FORMATS, MAX_AGENTS, MAX_AT_START, MAX_ROUTINES, MAX_RUNS, MAX_TOPIC, RESEARCH_KEY, SCHEDULES, ableAgents, blockedReason, clock,
  dueRoutines, lastRunWords, loadRoutines, localDay, markRun, namesWords, normalizeJob, researchMessage, saveRoutines, scheduleWords,
  upsertRoutine,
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
    { agent: made.agents.join(), topic: made.topic, schedule: made.schedule, format: made.format, project: made.project, enabled: made.enabled },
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
  assert.ok(researchMessage(job({ at: "09:00", weekdays: true }), { routine: true }).startsWith("Research job (routine: weekdays at 09:00)"));
  assert.doesNotMatch(again, /Several AIs/);
  assert.match(researchMessage(job({ agents: ["claude", "qwen"] })), /Several AIs have this job\. Each answers on its own/);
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
  assert.equal(blockedReason(job({ agents: ["nobody", "gone"] }), agents, conversations), "Its AIs are no longer here.");
  // With several AIs, one that can take the job is enough, and only those are asked.
  assert.equal(blockedReason(job({ agents: ["grok", "nobody", "qwen"] }), agents, conversations), "");
  assert.deepEqual(ableAgents(job({ agents: ["grok", "nobody", "qwen", "gemini", "claude"] }), agents), ["qwen", "claude"]);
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

test("a job can go to several AIs; a routine kept by 0.3.92 still loads", () => {
  const many = normalizeJob({ agents: ["claude", " qwen ", "claude", "", "a", "b", "c", "d", "e"], conversation: "c1", topic: "Compare them" }).job;
  assert.deepEqual(many.agents, ["claude", "qwen", "a", "b", "c", "d"]);
  assert.equal(many.agents.length, MAX_AGENTS);
  assert.match(normalizeJob({ agents: [], conversation: "c1", topic: "Find it" }).error, /Choose an AI/);
  const old = JSON.stringify([{ id: "r1", agent: "claude", conversation: "c1", topic: "Check the build", schedule: "daily", format: "status", enabled: true, lastDay: "2026-12-24", lastStart: "s", lastRun: 5 }]);
  const [kept] = loadRoutines(store(old));
  assert.deepEqual({ agents: kept.agents, at: kept.at, weekdays: kept.weekdays, runs: kept.runs, lastDay: kept.lastDay }, { agents: ["claude"], at: "", weekdays: false, runs: [], lastDay: "2026-12-24" });
  assert.equal(namesWords(["Claude"]), "Claude");
  assert.equal(namesWords(["Claude", "Gemini"]), "Claude and Gemini");
  assert.equal(namesWords(["Claude", "Gemini", "Qwen"]), "Claude, Gemini and Qwen");
  assert.equal(namesWords([]), "");
});

test("a daily routine can wait for a time of day and skip the weekend", () => {
  const base = { startId: "s1", agents, conversations };
  const friday = { ...base, today: "2026-12-25", weekday: 5 };
  const timed = job({ at: "09:00" });
  assert.deepEqual(dueRoutines([timed], { ...friday, minutes: 8 * 60 + 59 }), []);
  assert.deepEqual(dueRoutines([timed], { ...friday, minutes: 9 * 60 }).map((r) => r.id), ["r1"]);
  assert.deepEqual(dueRoutines([timed], { ...friday, minutes: 23 * 60 }).map((r) => r.id), ["r1"], "opened late, it still runs that day");
  const sent = markRun([timed], "r1", { today: "2026-12-25", startId: "s1", now: 1 });
  assert.deepEqual(dueRoutines(sent, { ...friday, minutes: 23 * 60 }), [], "once a day");
  const weekdays = job({ weekdays: true });
  for (const [weekday, due] of [[0, false], [1, true], [5, true], [6, false]]) {
    assert.equal(dueRoutines([weekdays], { ...base, today: "2026-12-2x", weekday, minutes: 600 }).length === 1, due, `day ${weekday}`);
  }
  // A time or weekdays means nothing outside "every day", and a bad time is no time.
  assert.deepEqual([job({ schedule: "start", at: "09:00", weekdays: true })].map((r) => [r.at, r.weekdays]), [["", false]]);
  for (const bad of ["9:00", "24:00", "09:60", "noon", 900, null]) assert.equal(job({ at: bad }).at, "", String(bad));
  assert.equal(job({ at: "00:00" }).at, "00:00");
  assert.equal(scheduleWords(job()), "every day");
  assert.equal(scheduleWords(job({ at: "07:30" })), "every day at 07:30");
  assert.equal(scheduleWords(job({ weekdays: true, at: "07:30" })), "weekdays at 07:30");
  assert.equal(scheduleWords(job({ schedule: "start" })), "every start");
  assert.deepEqual(clock(new Date(2026, 11, 25, 9, 5)), { today: "2026-12-25", minutes: 545, weekday: 5 });
});

test("each run is remembered so its answer can be opened, newest first and bounded", () => {
  let list = [job()];
  for (let n = 1; n <= MAX_RUNS + 3; n += 1) list = markRun(list, "r1", { today: "d", startId: "s", now: n, event: `e${n}` });
  assert.equal(list[0].runs.length, MAX_RUNS);
  assert.deepEqual(list[0].runs.slice(0, 2), [{ at: MAX_RUNS + 3, event: `e${MAX_RUNS + 3}` }, { at: MAX_RUNS + 2, event: `e${MAX_RUNS + 2}` }]);
  // A run with no message id is still counted as run, but adds nothing to open.
  const quiet = markRun(list, "r1", { today: "d2", startId: "s", now: 99 });
  assert.equal(quiet[0].runs.length, MAX_RUNS);
  assert.equal(quiet[0].lastDay, "d2");
  // History survives being stored, and junk in it is dropped.
  const storage = store();
  saveRoutines(storage, [{ ...list[0], runs: [...list[0].runs.slice(0, 2), { at: "x", event: "e" }, { at: 3 }, null] }]);
  assert.deepEqual(loadRoutines(storage)[0].runs.map((run) => run.event), [`e${MAX_RUNS + 3}`, `e${MAX_RUNS + 2}`]);
});

test("the Research menu's scheduler is safe across reloads, retries and edits", () => {
  const menu = readFileSync(new URL("../src/ResearchMenu.tsx", import.meta.url), "utf8");
  // The window reloads after a screen-only update and after the demo: that is not the app starting.
  assert.match(menu, /sessionStorage\.getItem\("consilium\.research-start"\)/);
  assert.match(menu, /sessionStorage\.setItem\("consilium\.research-start", fresh\)/);
  // A round sends each routine as it now is, and one being sent is not sent again beside itself.
  assert.match(menu, /const routine = live\.current\.routines\.find\(\(r\) => r\.id === listed\.id\);\s*if \(!routine\?\.enabled \|\| blockedReason\(/);
  assert.match(menu, /if \(going\.current\.has\(routine\.id\)\) return;/);
  // A new routine is already kept when its first send fails, so the form then edits it.
  assert.match(menu, /setForm\(\{ \.\.\.form, id: job\.id, editing: true \}\);\s*await run\(job\);/);
});
