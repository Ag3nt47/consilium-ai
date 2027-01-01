import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import {
  FAIRNESS, MIN_SAMPLES, MIN_TAIL_SAMPLES, TOO_FEW, WINDOWS, commandsCell, compact, enough, localCell, percentile, plausibleRange,
  scoreRow, scoreRows, shareWords, suggestion, summaryLines, summaryText, tasksCell, timeCell, tokensCell, turnsCell, windowOf,
  windowStart,
} from "../src/scorecard-figures.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

/** One AI's counts as the app sends them, with nothing recorded unless the test says so. */
const facts = (agent, over = {}) => ({
  agent, models: [], answered: 0, could_not_answer: 0, input_tokens: 0, output_tokens: 0, token_turns: 0, waits_ms: [],
  tasks_taken: 0, tasks_finished: 0, tasks_handed_on: 0, tasks_blocked: 0, tasks_reopened: 0,
  commands_succeeded: 0, commands_failed: 0, commands_unknown: 0, commands_denied: 0,
  local_turns: 0, local_corrected: 0, local_handed_over: 0, local_checks_failed: 0, speeds: [], ...over,
});
const seconds = (...values) => values.map((value) => value * 1000);
const names = { claude: "Claude", gemini: "Gemini", gpt: "ChatGPT", qwen: "Qwen Coder", grok: "Grok" };

test("task kind narrows task counts and comparisons, keeping other measurements and sample limits intact", () => {
  const overall = [facts("gpt", { tasks_taken: 10, tasks_finished: 8, tasks_blocked: 1, tasks_handed_on: 1, tasks_reopened: 1,
    answered: 11, commands_succeeded: 12, output_tokens: 920, waits_ms: seconds(1, 2, 3, 4, 5),
    task_kinds: {
      code: { tasks_taken: 6, tasks_finished: 5, tasks_handed_on: 1 },
      data: { tasks_taken: 4, tasks_finished: 3, tasks_blocked: 1, tasks_reopened: 1 },
    } })];
  const memberIds = ["gpt"];
  const [code] = scoreRows(overall, memberIds, "code").rows;
  assert.deepEqual([code.tasksTaken, code.tasksFinished, code.tasksHandedOn, code.tasksBlocked, code.tasksReopened], [6, 5, 1, 0, 0]);
  assert.deepEqual([code.answered, code.commandsRun, code.outputTokens, code.typicalWait], [11, 12, 920, 3000]);
  assert.equal(code.finishedShare, 5 / 6);
  const data = scoreRow(overall[0], "data");
  assert.deepEqual([data.finishedShare, data.tasksBlocked, data.tasksReopened, data.tasksHandedOn], [null, 1, 1, 0]);
  assert.equal(scoreRow(overall[0], "writing").tasksTaken, 0);
  assert.equal(scoreRow(overall[0]).tasksTaken, 10);
  const older = facts("gpt", { tasks_taken: 7 });
  assert.equal(scoreRow(older, "unknown").tasksTaken, 7);
  assert.equal(scoreRow(older, "code").tasksTaken, 0);
  const report = { overall, here: [older], project: "guide", from: 1, to: 2 };
  const copied = summaryText(report, { names, memberIds, taskKind: "code" });
  assert.match(copied, /filtered to “Code”/);
  assert.match(copied, /ChatGPT finished 5 of the 6 tasks/);
  assert.doesNotMatch(copied, /8 of 10/);
  assert.doesNotMatch(summaryText(report, { names, memberIds, scope: "project", taskKind: "code" }), /ChatGPT finished/);
  assert.equal(summaryText(report, { names, memberIds, taskKind: "__proto__" }), summaryText(report, { names, memberIds }));
});

test("a window is whole days of this computer's time, and an unknown one is the week", () => {
  assert.deepEqual(WINDOWS.map((window) => [window.id, window.label, window.days]), [["today", "Today", 1], ["7d", "7 days", 7], ["30d", "30 days", 30]]);
  const now = new Date(2026, 11, 25, 15, 30, 12).getTime();
  assert.equal(windowStart("today", now), new Date(2026, 11, 25).getTime());
  assert.equal(windowStart("7d", now), new Date(2026, 11, 19).getTime());
  assert.equal(windowStart("30d", now), new Date(2026, 10, 26).getTime());
  // Midnight itself belongs to the day that starts then.
  assert.equal(windowStart("today", new Date(2026, 11, 25).getTime()), new Date(2026, 11, 25).getTime());
  assert.equal(windowOf("a year").id, "7d");
  assert.equal(windowStart("a year", now), windowStart("7d", now));
});

test("the slow end is the value nine turns in ten stayed under, and bad values are left out", () => {
  const ten = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
  assert.equal(percentile(ten, 0.9), 9);
  assert.equal(percentile([...ten, 11], 0.9), 10);
  assert.equal(percentile([5, 1, 3], 0.5), 3);
  assert.equal(percentile([7], 0.9), 7);
  assert.equal(percentile([4, null, undefined, Number.NaN, -1, 2], 1), 4);
  assert.equal(percentile([], 0.9), null);
  assert.equal(percentile(null, 0.9), null);
  // The order of what was passed in is left alone.
  const given = [3, 1, 2];
  percentile(given, 0.9);
  assert.deepEqual(given, [3, 1, 2]);
});

test("a share is only given from the minimum of samples, and the count is always said", () => {
  assert.equal(MIN_SAMPLES, 5);
  assert.equal(MIN_TAIL_SAMPLES, 10);
  assert.equal(enough(4), false);
  assert.equal(enough(5), true);
  assert.equal(enough(9, MIN_TAIL_SAMPLES), false);
  assert.equal(shareWords(14, 16), "14 of 16 (88%)");
  assert.equal(shareWords(5, 5), "5 of 5 (100%)");
  assert.equal(shareWords(2, 3), "too few to say (2 of 3)");
  assert.equal(shareWords(0, 4), "too few to say (0 of 4)");
  assert.equal(shareWords(0, 0), "none");
  assert.equal(compact(812), "812");
  assert.equal(compact(4_050), "4.0k");
  assert.equal(compact(45_300), "45k");
  assert.equal(compact(999_949), "1000k");
  assert.equal(compact(999_950), "1.0M");
  assert.equal(compact(6_020_000), "6.0M");
  assert.equal(compact(-3), "0");
});

test("one AI's figures: each is null below its minimum and the counts stay", () => {
  const row = scoreRow(facts("claude", {
    models: ["a-model"], answered: 31, could_not_answer: 2, input_tokens: 1_510_000, output_tokens: 83_400, token_turns: 30,
    waits_ms: seconds(10, 20, 30, 40, 50, 60, 70, 80, 90, 300), tasks_taken: 16, tasks_finished: 14, tasks_handed_on: 1, tasks_reopened: 1,
    commands_succeeded: 40, commands_failed: 10, commands_unknown: 2, commands_denied: 3,
  }));
  assert.equal(row.typicalWait, 55_000);
  assert.equal(row.slowWait, 90_000, "one slow turn in ten does not set the slow end");
  assert.equal(row.finishedShare, 14 / 16);
  assert.deepEqual([row.commandsRun, row.commandsJudged, row.failedShare], [52, 50, 0.2]);
  assert.equal(row.empty, false);
  assert.deepEqual(turnsCell(row), { main: "31 answered", note: "2 could not answer" });
  assert.deepEqual(timeCell(row), { main: "55 s typical", note: "one in ten took 1 min 30 s or more; 10 timed turns" });
  assert.deepEqual(tokensCell(row), { main: "1.5M in, 83k out", note: "30 turns reported" });
  assert.deepEqual(tasksCell(row), { main: "14 of 16 finished (88%)", note: "1 handed on; 1 reopened after done" });
  assert.deepEqual(commandsCell(row), { main: "52 run", note: "10 ended in an error (20%); 3 denied" });
  assert.deepEqual(localCell(row), { main: "", note: "" }, "a cloud AI has no work-log figures");

  // Below the minimum: the count is given, the rate is not.
  const few = scoreRow(facts("gemini", {
    answered: 4, waits_ms: seconds(12, 14, 300, 16), tasks_taken: 4, tasks_finished: 4, tasks_blocked: 1, commands_succeeded: 1, commands_failed: 2,
  }));
  assert.deepEqual([few.typicalWait, few.slowWait, few.finishedShare, few.failedShare], [null, null, null, null]);
  assert.deepEqual(timeCell(few), { main: TOO_FEW, note: "4 timed turns; 5 needed" });
  assert.deepEqual(tasksCell(few), { main: TOO_FEW, note: "4 of 4 finished; 5 tasks needed; 1 blocked" });
  assert.deepEqual(commandsCell(few), { main: "3 run", note: "2 of 3 ended in an error (too few to say as a share)" });
  assert.deepEqual(tokensCell(few), { main: "not reported", note: "" }, "no tokens reported is said, not shown as zero");
  // Five turns give a typical time, but the slow end waits for ten.
  const five = scoreRow(facts("gpt", { waits_ms: seconds(1, 2, 3, 4, 500) }));
  assert.deepEqual(timeCell(five), { main: "3.0 s typical", note: "slow end needs 10 turns; 5 timed turns" });
  // Nothing at all.
  const none = scoreRow(facts("grok"));
  assert.equal(none.empty, true);
  assert.deepEqual([turnsCell(none).main, timeCell(none).main, tasksCell(none).main, commandsCell(none).main], ["none", "not timed", "none taken", "none"]);
  // Only denials, or only boxes whose ending was not recorded.
  assert.deepEqual(commandsCell(scoreRow(facts("grok", { commands_denied: 2 }))), { main: "0 run", note: "2 denied" });
  assert.deepEqual(commandsCell(scoreRow(facts("grok", { commands_unknown: 6 }))), { main: "6 run", note: "" });
  // Counts that could not be are held to what can be: never more finished than taken.
  assert.equal(scoreRow(facts("grok", { tasks_taken: 5, tasks_finished: 9 })).finishedShare, 1);
  for (const broken of [null, undefined, {}, "x", { agent: "a", waits_ms: "soon", answered: "many", tasks_taken: -4 }]) {
    assert.equal(scoreRow(broken).empty, true, JSON.stringify(broken));
  }
});

test("a local AI's row adds what its work log holds", () => {
  const row = scoreRow(facts("qwen", {
    models: ["qwen2.5-coder:7b"], answered: 17, waits_ms: seconds(4, 5, 6, 7, 8, 9), local_turns: 22, local_corrected: 7, local_handed_over: 4,
    local_checks_failed: 2, speeds: [14, 15, 16, 17, 18, 0],
  }));
  assert.deepEqual(localCell(row), { main: "16 tokens/s typical", note: "7 of 22 corrected (32%); 4 hand-overs; 2 failed a check" });
  const few = scoreRow(facts("llama", { local_turns: 3, local_corrected: 2, local_handed_over: 1, speeds: [9, 11] }));
  assert.deepEqual(localCell(few), { main: "speed: too few to say (2 turns)", note: "2 of 3 corrected (too few to say as a share); 1 hand-over" });
  assert.equal(localCell(scoreRow(facts("llama", { local_turns: 1 }))).main, "no speed reported");
  assert.equal(few.empty, false);
});

test("the table has a row for each member of the council, and names who else has records", () => {
  const { rows, others } = scoreRows([facts("gemini", { answered: 2 }), facts("zed", { answered: 1 }), facts("claude", { answered: 5 }), facts("ada", { answered: 1 }), null], ["claude", "gpt", "gemini"]);
  assert.deepEqual(rows.map((row) => [row.agent, row.answered, row.empty]), [["claude", 5, false], ["gpt", 0, true], ["gemini", 2, false]]);
  assert.deepEqual(others, ["ada", "zed"]);
  assert.deepEqual(scoreRows(null, null), { rows: [], others: [] });
});

test("the range a share could lie in narrows with more tasks", () => {
  const [low, high] = plausibleRange(14, 16);
  assert.ok(low > 0.68 && low < 0.69 && high > 0.95 && high < 0.96, `${low} ${high}`);
  const [fewLow, fewHigh] = plausibleRange(7, 8);
  assert.ok(fewLow < low && fewHigh > high, "the same share from half the tasks is less certain");
  assert.deepEqual(plausibleRange(0, 0), [0, 1]);
  const [none] = plausibleRange(0, 10);
  const [, every] = plausibleRange(10, 10);
  assert.equal(none, 0);
  assert.equal(every, 1);
});

test("the suggestion says only what the counts support", () => {
  const council = (list) => scoreRows(list, list.map((item) => item.agent)).rows;
  // Enough tasks, and a gap chance does not explain.
  const clear = suggestion(council([
    facts("gemini", { tasks_taken: 9, tasks_finished: 3, waits_ms: seconds(60, 62, 64, 66, 68, 70) }),
    facts("claude", { tasks_taken: 16, tasks_finished: 14, waits_ms: seconds(40, 42, 44, 46, 48) }),
    facts("qwen", { tasks_taken: 2, tasks_finished: 1 }),
    facts("grok"),
  ]), { names, project: "trail-guide", window: "7d" });
  assert.deepEqual(clear.lines, [
    "In trail-guide over the last 7 days, Claude finished 14 of the 16 tasks it took; Gemini 3 of 9.",
    "Claude's record on tasks in this project is ahead of Gemini's by more than chance would usually explain with this many tasks.",
    "Too few to say for the rest, which took fewer than 5 tasks: Qwen Coder with 2 and Grok with none.",
    "Typical time to answer in this project: Claude 44 s (5 turns); Gemini 1 min 05 s (6 turns).",
  ]);
  assert.equal(clear.ahead, "claude");

  // Too few: no rate, no pick, and the counts are said.
  const few = suggestion(council([facts("claude", { tasks_taken: 3, tasks_finished: 2 }), facts("gemini", { tasks_taken: 1 })]), { names, window: "today" });
  assert.deepEqual(few.lines, ["Too few to say: no AI in this council has taken 5 or more tasks on this computer today (Claude with 3 and Gemini with 1)."]);
  assert.equal(few.ahead, null);
  const nothing = suggestion(council([facts("claude"), facts("gemini")]), { names, project: "trail-guide", window: "30d" });
  assert.deepEqual(nothing.lines, ["Too few to say: no AI in this council has taken a task in this project over the last 30 days."]);
  assert.deepEqual(suggestion([], {}).lines, ["Too few to say: no AI in this council has taken a task on this computer over the last 7 days."]);

  // Enough tasks, but a gap that could be chance: no pick.
  const close = suggestion(council([facts("claude", { tasks_taken: 7, tasks_finished: 6 }), facts("gpt", { tasks_taken: 7, tasks_finished: 5 })]), { names, window: "7d" });
  assert.deepEqual(close.lines, [
    "Across every project on this computer over the last 7 days, Claude finished 6 of the 7 tasks it took; ChatGPT 5 of 7.",
    "The gap between Claude and ChatGPT is small enough to be chance with this many tasks, so these figures do not pick between them.",
  ]);
  assert.equal(close.ahead, null);
  // Ahead of one and not of another: said for the one, and still no pick.
  const mixed = suggestion(council([
    facts("claude", { tasks_taken: 52, tasks_finished: 47 }), facts("gpt", { tasks_taken: 44, tasks_finished: 36 }), facts("gemini", { tasks_taken: 23, tasks_finished: 12 }),
  ]), { names, window: "30d" });
  assert.deepEqual(mixed.lines.slice(1), [
    "Claude's record on tasks on this computer is ahead of Gemini's by more than chance would usually explain with this many tasks.",
    "The gap between Claude and ChatGPT is small enough to be chance with this many tasks, so these figures do not pick between them.",
  ]);
  assert.equal(mixed.ahead, null);
  const three = suggestion(council([
    facts("claude", { tasks_taken: 52, tasks_finished: 47 }), facts("gpt", { tasks_taken: 44, tasks_finished: 36 }), facts("grok", { tasks_taken: 8, tasks_finished: 6 }),
  ]), { names, window: "30d" });
  assert.equal(three.lines[1], "The gap between Claude and each of ChatGPT and Grok is small enough to be chance with this many tasks, so these figures do not pick between them.");
  // Level, and the larger count is named first.
  const level = suggestion(council([facts("gpt", { tasks_taken: 5, tasks_finished: 4 }), facts("claude", { tasks_taken: 10, tasks_finished: 8 })]), { names });
  assert.deepEqual(level.lines.slice(0, 2), [
    "Across every project on this computer over the last 7 days, Claude finished 8 of the 10 tasks it took; ChatGPT 4 of 5.",
    "Claude and ChatGPT are level, so these figures do not pick one.",
  ]);
  // Only one AI with enough: nothing to compare it with.
  const alone = suggestion(council([facts("claude", { tasks_taken: 8, tasks_finished: 7 }), facts("gpt", { tasks_taken: 2, tasks_finished: 2 })]), { names });
  assert.equal(alone.lines[1], "No other AI in this council has taken 5 or more tasks on this computer, so there is nothing to compare it with (ChatGPT with 2).");
  assert.equal(alone.ahead, null);
  assert.equal(suggestion(council([facts("claude", { tasks_taken: 8, tasks_finished: 7 })]), { names }).lines[1], "It is the only AI in this council, so there is nothing to compare it with.");
  // An AI the window has no name for is called by its id, never left blank.
  assert.match(suggestion(council([facts("custom-1", { tasks_taken: 6, tasks_finished: 6 })]), {}).lines[0], /, custom-1 finished 6 of the 6 tasks it took\.$/);
  // No line ever tells anyone whom to ask: the words describe a record and stop there.
  for (const said of [clear, few, close, mixed, level, alone]) {
    assert.ok(!said.lines.join(" ").match(/\b(should|ask|send|route|use|prefer|best|better|worse)\b/i), said.lines.join(" "));
  }
});

test("the copied summary holds the figures, the rule and the caution, and nothing else", () => {
  const report = {
    from: new Date(2026, 11, 19).getTime(), to: new Date(2026, 11, 25, 15, 30).getTime(), cloud_turn_log: true, local_work_log: true,
    overall: [
      facts("claude", { models: ["a-model"], answered: 44, token_turns: 44, input_tokens: 1_510_000, output_tokens: 83_000, waits_ms: seconds(30, 31, 32, 33, 34), tasks_taken: 16, tasks_finished: 14, commands_succeeded: 9, commands_failed: 1 }),
      facts("gemini", { answered: 21, could_not_answer: 3, tasks_taken: 9, tasks_finished: 3 }),
      facts("qwen", { models: ["qwen2.5-coder:7b"], answered: 3, local_turns: 4, local_corrected: 1, speeds: [15, 16, 17] }),
      facts("grok", { answered: 7 }),
    ],
    project: "trail-guide",
    here: [facts("claude", { answered: 9, tasks_taken: 3, tasks_finished: 3 })],
    read: { conversations: 9, conversations_left_out: 0, logs_shortened: 0, cloud_turns: 5, local_turns: 4, took_ms: 11 },
  };
  const text = summaryText(report, { memberIds: ["claude", "gemini", "qwen", "deepseek"], names: { ...names, deepseek: "DeepSeek" }, scope: "all", window: "7d" });
  assert.equal(text, [
    "Consilium scorecard: every conversation on this computer, 2026-12-19 00:00 to 2026-12-25 15:30.",
    "Built on this computer from 9 conversations, 5 timed cloud turns and 4 logged local turns.",
    "A share or a typical time is given for 5 samples or more (10 for the slow end); below that it reads \"too few to say\".",
    "No cost is shown: Consilium holds no price for any AI.",
    "",
    "Claude [a-model]:",
    "  Turns: 44 answered",
    "  Time to answer: 32 s typical (slow end needs 10 turns; 5 timed turns)",
    "  Tokens: 1.5M in, 83k out (44 turns reported)",
    "  Tasks: 14 of 16 finished (88%)",
    "  Command boxes: 10 run (1 ended in an error (10%))",
    "",
    "Gemini:",
    "  Turns: 21 answered (3 could not answer)",
    "  Time to answer: not timed",
    "  Tokens: not reported",
    "  Tasks: 3 of 9 finished (33%)",
    "  Command boxes: none",
    "",
    "Qwen Coder [qwen2.5-coder:7b]:",
    "  Turns: 3 answered",
    "  Time to answer: not timed",
    "  Tokens: not reported",
    "  Tasks: none taken",
    "  Command boxes: none",
    "  Local work log: speed: too few to say (3 turns) (1 of 4 corrected (too few to say as a share); 0 hand-overs)",
    "",
    "DeepSeek: nothing recorded.",
    "",
    "Not in this council, with records in the window: Grok.",
    "",
    "Across every project on this computer over the last 7 days, Claude finished 14 of the 16 tasks it took; Gemini 3 of 9.",
    "Claude's record on tasks on this computer is ahead of Gemini's by more than chance would usually explain with this many tasks.",
    "Too few to say for the rest, which took fewer than 5 tasks: Qwen Coder with none and DeepSeek with none.",
    "",
    FAIRNESS,
  ].join("\n"));
  // The project's own counts, when asked for; the project's name is a folder name, never a path.
  const here = summaryText(report, { memberIds: ["claude", "gemini"], names, scope: "project", window: "7d" });
  assert.match(here, /^Consilium scorecard: conversations in the project trail-guide, /);
  assert.match(here, /Tasks: too few to say \(3 of 3 finished; 5 tasks needed\)/);
  assert.match(here, /Too few to say: no AI in this council has taken 5 or more tasks in this project over the last 7 days \(Claude with 3 and Gemini with none\)\./);
  // With no project, asking for the project's counts gives everything, and says so.
  assert.match(summaryText({ ...report, project: null, here: [] }, { memberIds: ["claude"], names, scope: "project" }), /^Consilium scorecard: every conversation on this computer, /);
  assert.equal(summaryText(null), "Consilium scorecard: nothing was read.");
  assert.deepEqual(summaryLines(scoreRow(facts("grok")), "Grok"), ["Grok: nothing recorded."]);
  assert.match(FAIRNESS, /not a fair ranking/);
});

test("the timing log is on by default, has its switch in the scorecard, and stays on this computer", () => {
  const config = read("src-tauri/src/config.rs");
  const lib = read("src-tauri/src/lib.rs");
  const api = read("src/api.ts");
  const demo = read("src/demo.ts");
  const app = read("src/App.tsx");
  const panel = read("src/Scorecard.tsx");
  assert.match(config, /#\[serde\(default = "yes"\)\]\s+pub cloud_turn_log: bool,/);
  assert.match(config, /cloud_turn_log: true,/);
  for (const [call, command] of [["scorecard", "read_scorecard"], ["setCloudTurnLog", "set_cloud_turn_log"], ["clearCloudTurnLog", "clear_cloud_turn_log"]]) {
    assert.match(api, new RegExp(`${call}: .*invoke<[^>]+>\\("${command}"`));
    assert.match(demo, new RegExp(`${call}: async`));
    assert.match(lib, new RegExp(`^\\s+${command},$`, "m"));
  }
  // One way in, beside the usage figures, and nothing else of it in the main window's file.
  assert.equal(app.split("\n").filter((line) => /scorecard/i.test(line)).length, 2, "an import and a mount point");
  assert.match(app, /<ScorecardButton conversation=\{current\} members=\{members\} agents=\{agents\} \/>\s+<button title="Close the Usage panel"/);
  assert.match(panel, /Time cloud AIs' turns for the scorecard/);
  assert.match(panel, /The log stays on this computer: it is never sent to an AI, never synced to a linked computer, and not part of any\s+export\./);
  assert.match(panel, /No request and no reply is\s+saved\./);
  assert.match(panel, /Consilium holds no price for any AI, and none is invented\./);
  assert.match(panel, /No AI receives these figures/);
  assert.match(panel, /useCapability\("measured_completion"\)/);
  assert.match(panel, /report\.audit\.reason/);
  for (const label of ["Copy summary", "Open the logs' folder", "Clear the timing log", "Keep the log", "Refresh"]) assert.ok(panel.includes(label), label);
  assert.match(panel, /Delete every timed cloud turn from this computer\? This cannot be undone\./);
  assert.ok(panel.includes("{FAIRNESS}"), "the caution about comparing is in the window");

  // Only the engine writes the timing log, and only the scorecard and its commands read it:
  // nothing that builds a prompt, talks to a linked computer or writes an export touches either.
  const sources = readdirSync(new URL("../src-tauri/src/", import.meta.url), { recursive: true }).map(String).filter((name) => name.endsWith(".rs"));
  const users = (needle) => sources.filter((name) => read(`src-tauri/src/${name.replaceAll("\\", "/")}`).includes(needle)).map((name) => name.replaceAll("\\", "/")).sort();
  assert.deepEqual(users("cloud_turn_log::"), ["engine.rs", "lib.rs", "scorecard.rs"]);
  // (The scorecard's own file names itself where it says how to run its measurement.)
  assert.deepEqual(users("scorecard::"), ["engine.rs", "lib.rs", "scorecard.rs"]);
  const engine = read("src-tauri/src/engine.rs");
  const completion = engine.slice(engine.indexOf("    fn completion_audit("), engine.indexOf("    pub fn board_changed("));
  assert.match(completion, /scorecard::audit::select\(self, conv, members, &usage, &auditor\)/);
  assert.deepEqual(engine.match(/scorecard::[\w:]+/g), ["scorecard::audit::select", "scorecard::build", "scorecard::build"],
    "the opt-in completion tie-break is the only production selection and two tests read timing figures");
  const audit = read("src-tauri/src/scorecard_audit.rs").split("#[cfg(test)]")[0];
  assert.doesNotMatch(audit, /cloud_turn_log|local_work_log|prompt::|peer_sync|store\.append|\.send_|send_to/);
  assert.match(audit, new RegExp(`const MIN_TASKS: u32 = ${MIN_SAMPLES};`));
  assert.match(audit, /let z = 1\.645;/);
  for (const file of ["cloud_turn_log.rs", "scorecard.rs"]) {
    assert.ok(!read(`src-tauri/src/${file}`).split("#[cfg(test)]")[0].match(/peer_sync|prompt::|\.send_|send_to|store\.append|\.append_/), `${file} builds no prompt, sends nothing and adds nothing to a conversation`);
  }
  // In the window's code, only the scorecard's own files and the two that carry its type know of it.
  const front = readdirSync(new URL("../src/", import.meta.url), { recursive: true }).map(String).filter((name) => /\.(tsx?|mjs)$/.test(name) && !name.endsWith(".d.mts"));
  const readers = front.filter((name) => /scorecard-figures\.mjs|api\.scorecard\(/.test(read(`src/${name.replaceAll("\\", "/")}`))).map((name) => name.replaceAll("\\", "/")).sort();
  assert.deepEqual(readers, ["Scorecard.tsx", "api.ts", "demo.ts"]);
});

test("a line of the timing log holds these fields and no others", () => {
  const recorder = read("src-tauri/src/cloud_turn_log.rs");
  const fields = recorder.match(/pub struct Entry \{([\s\S]*?)\n\}/)[1].match(/pub (\w+):/g).map((field) => field.slice(4, -1));
  assert.deepEqual(fields, ["id", "ts", "conversation", "agent", "model", "review", "duration_ms", "ended"]);
  const endings = recorder.match(/pub enum Ended \{([\s\S]*?)\n\}/)[1].match(/^\s+[A-Z]\w+,/gm).map((line) => line.trim().replace(",", ""));
  assert.deepEqual(endings, ["Answered", "Stopped", "OutOfUsage", "Error"]);
});

test("no two files in src differ only by the case of their name", () => {
  // Windows and macOS find a file whatever the case of its name. `./Scorecard` beside
  // a `scorecard.mjs` therefore opened the wrong one there, and the build failed on those two
  // systems while passing on Linux.
  const seen = new Map();
  for (const name of readdirSync(new URL("../src/", import.meta.url))) {
    const stem = name.slice(0, name.indexOf(".") === -1 ? name.length : name.indexOf("."));
    const key = stem.toLowerCase();
    if (!seen.has(key)) seen.set(key, stem);
    assert.equal(seen.get(key), stem, `${name} clashes with ${seen.get(key)} on Windows and macOS`);
  }
});

test("copied scorecards disclose missing conversations and shortened histories", () => {
  const report = { overall: [], here: [], project: "example", from: 1, to: 2,
    read: { conversations: 200, conversations_left_out: 3, logs_shortened: 1 } };
  for (const scope of ["all", "project"]) {
    const text = summaryText(report, { scope, taskKind: "code" });
    assert.doesNotMatch(text, /every conversation on this computer/);
    assert.match(text, /3 conversations left out/);
    assert.match(text, /only the newest part of 1 conversation was read/i);
  }
  const shortened = summaryText({ ...report, read: { logs_shortened: 2 } });
  assert.match(shortened, /only the newest part of 2 conversations was read/i);
  assert.doesNotMatch(shortened, /left out/);
});
