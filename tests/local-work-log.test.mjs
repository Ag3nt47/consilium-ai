import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import {
  COPIED_TROUBLE, OUTCOMES, SHOWN_ROWS, correctionLabel, durationWords, filterTurns, median, modelsOf, outcomeLabel, percentWords,
  speedWords, stamp, summarize, summaryLine, summaryText, wentCleanly,
} from "../src/local-work-log.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

let next = 0;
const turn = (over = {}) => ({
  id: `t${++next}`, ts: 1_700_000_000_000 + next * 60_000, conversation: "c1", agent: "Qwen", model: "qwen2.5-coder:7b", computer: "studio",
  mode: "code", asked: "Fix the pager", request_chars: 9000, request_cut: false, window_tokens: 8192, prompt_tokens: 2500, reply_tokens: 80,
  requests: 1, duration_ms: 5000, first_token_ms: null, tokens_per_second: 16, speed_from: "wall_clock", thinking: null, thinking_chars: 0,
  command_boxes: 1, boxes_posted: 1, corrections: [], retries: 0, steps: [], handover: null, replied: "", outcome: "answered", error: null,
  ...over,
});
const llama = { agent: "Llama", model: "llama3.1:8b", computer: "Computer B" };

const log = [
  turn({ tokens_per_second: 10 }),
  turn({ tokens_per_second: 30, corrections: ["looking", "looking", "held"], steps: ["Sent back: It kept looking around; asking it to act"] }),
  turn({ tokens_per_second: 20, corrections: ["looking"] }),
  turn({ tokens_per_second: null, speed_from: null, corrections: ["survey"] }),
  turn({ outcome: "handed_over", duration_ms: 3000, handover: { to: "claude", reason: "needs the internet" }, steps: ["Handed over to claude: needs the internet"] }),
  turn({ outcome: "stopped", tokens_per_second: null, duration_ms: 90_000 }),
  turn({ outcome: "error", tokens_per_second: null, error: "Qwen: request failed (HTTP 500)" }),
  turn({ ...llama, tokens_per_second: 41.26, thinking_chars: 300, thinking: "It pages by ten." }),
  turn({ ...llama, outcome: "timed_out", tokens_per_second: null, duration_ms: 900_000, error: "The paired model host timed out." }),
];

test("each model gets its turns, its clean share, a typical speed, its hand-overs and its most frequent correction", () => {
  const [qwen, other] = summarize(log);
  assert.deepEqual(
    { model: qwen.model, computers: qwen.computers, turns: qwen.turns, clean: qwen.clean, handovers: qwen.handovers, stopped: qwen.stopped, failed: qwen.failed, thought: qwen.thought },
    { model: "qwen2.5-coder:7b", computers: ["studio"], turns: 7, clean: 1, handovers: 1, stopped: 1, failed: 1, thought: 0 },
  );
  assert.equal(qwen.cleanShare, 1 / 7);
  // The middle of the speeds that were reported (10, 16, 20, 30); a turn with none is left out.
  assert.equal(qwen.speed, 18);
  // The middle wait of the turns that produced an answer; a stopped or failed turn says nothing about it.
  assert.equal(qwen.wait, 5000);
  // A correction counts once for a turn, however often it happened in it.
  assert.deepEqual(qwen.topCorrection, { key: "looking", turns: 2 });
  assert.deepEqual(
    { model: other.model, turns: other.turns, clean: other.clean, speed: other.speed, failed: other.failed, thought: other.thought, top: other.topCorrection },
    { model: "llama3.1:8b", turns: 2, clean: 1, speed: 41.26, failed: 1, thought: 1, top: null },
  );
  // The busiest model comes first; a tie between corrections goes to the name that sorts first.
  assert.deepEqual(modelsOf(log), ["qwen2.5-coder:7b", "llama3.1:8b"]);
  assert.deepEqual(summarize([turn({ corrections: ["survey"] }), turn({ corrections: ["echo"] })])[0].topCorrection, { key: "echo", turns: 1 });
  // Nothing in, nothing out; lines that are not turns are skipped, not counted.
  assert.deepEqual(summarize([]), []);
  assert.deepEqual(summarize(null), []);
  assert.equal(summarize([null, "x", turn()])[0].turns, 1);
  const quiet = summarize([turn({ outcome: "stopped", tokens_per_second: null })])[0];
  assert.deepEqual({ speed: quiet.speed, wait: quiet.wait, share: quiet.cleanShare }, { speed: null, wait: null, share: 0 });
});

test("a turn went cleanly only when it answered with nothing corrected", () => {
  assert.equal(wentCleanly(turn()), true);
  assert.equal(wentCleanly(turn({ corrections: ["held"] })), false);
  for (const outcome of ["handed_over", "stopped", "timed_out", "error"]) assert.equal(wentCleanly(turn({ outcome })), false, outcome);
  assert.equal(wentCleanly(null), false);
});

test("the filters narrow by model, by ending, or by both", () => {
  assert.equal(filterTurns(log).length, log.length);
  assert.equal(filterTurns(log, { model: "llama3.1:8b" }).length, 2);
  assert.equal(filterTurns(log, { outcome: "answered" }).length, 5);
  assert.deepEqual(filterTurns(log, { model: "llama3.1:8b", outcome: "timed_out" }).map((entry) => entry.error), ["The paired model host timed out."]);
  assert.deepEqual(filterTurns(log, { model: "none" }), []);
  // Every ending the log writes can be chosen, and has a label.
  assert.deepEqual(OUTCOMES.map((outcome) => outcome.id), ["answered", "handed_over", "stopped", "timed_out", "error"]);
  assert.equal(outcomeLabel("handed_over"), "Handed over");
  assert.equal(outcomeLabel("later_build"), "later_build");
  assert.equal(SHOWN_ROWS, 100);
});

test("figures are worded plainly and a missing figure is said as nothing", () => {
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 2, 3]), 2.5);
  assert.equal(median([null, undefined, Number.NaN]), null);
  assert.equal(median([]), null);
  assert.deepEqual([durationWords(800), durationWords(9_940), durationWords(42_400), durationWords(185_000)], ["0.8 s", "9.9 s", "42 s", "3 min 05 s"]);
  assert.deepEqual([durationWords(null), durationWords(-1)], ["", ""]);
  assert.deepEqual([speedWords(4.26), speedWords(41.26), speedWords(null), speedWords(0)], ["4.3 tokens/s", "41 tokens/s", "", ""]);
  assert.deepEqual([percentWords(1 / 7), percentWords(1), percentWords(Number.NaN)], ["14%", "100%", "0%"]);
  assert.match(stamp(1_700_000_000_000), /^2023-11-1[45] \d\d:\d\d$/);
  assert.equal(correctionLabel("looking"), "kept looking without acting");
  assert.equal(correctionLabel("some_new_name"), "some new name");
});

test("the copied summary is plain text an AI can be handed: the figures, then the turns that went wrong", () => {
  const text = summaryText(log, { kept: 40 });
  const lines = text.split("\n");
  const times = log.map((entry) => entry.ts);
  assert.equal(lines[0], `Consilium local AI work log: 9 turns of 40 kept, ${stamp(Math.min(...times))} to ${stamp(Math.max(...times))}.`);
  assert.equal(
    lines[3],
    "qwen2.5-coder:7b on studio: 1 of 7 turns answered with nothing corrected or handed over (14%); typical speed 18 tokens/s; typical wait 5.0 s; 1 hand-over; 1 stopped; 1 failed or timed out; most frequent correction: kept looking without acting (2 turns).",
  );
  assert.equal(lines[4], "llama3.1:8b on Computer B: 1 of 2 turns answered with nothing corrected or handed over (50%); typical speed 41 tokens/s; typical wait 5.0 s; 0 hand-overs; 1 failed or timed out; no corrections.");
  assert.equal(lines[6], "Newest turns that did not go cleanly (7):");
  // Newest first, each with how it ended and what happened.
  assert.equal(lines[7], `- ${stamp(log[8].ts)} llama3.1:8b [Timed out, 15 min 00 s] asked: Fix the pager`);
  assert.equal(lines[8], "    Error: The paired model host timed out.");
  assert.ok(text.includes("[Handed over, 3.0 s, 16 tokens/s (wall clock)] asked: Fix the pager\n    Handed over to claude: needs the internet"), text);
  // The thinking is not copied, and neither is a turn that went cleanly.
  assert.ok(!text.includes("It pages by ten."));
  assert.equal(lines.filter((line) => line.startsWith("- ")).length, 7);
  // Long logs stay short enough to paste, and an empty one says so.
  const many = Array.from({ length: 60 }, () => turn({ outcome: "error", error: "x".repeat(600), asked: "word ".repeat(100) }));
  const long = summaryText(many).split("\n");
  assert.equal(long.filter((line) => line.startsWith("- ")).length, COPIED_TROUBLE);
  assert.ok(long.every((line) => line.length < 320), String(Math.max(...long.map((line) => line.length))));
  assert.ok(!long[0].includes("kept,") && long[0].includes("60 turns,"), long[0]);
  assert.equal(summaryText([]), "Consilium local AI work log: no turns are logged.");
  assert.equal(summaryLine(summarize([turn({ tokens_per_second: null, computer: "" })])[0]),
    "qwen2.5-coder:7b: 1 of 1 turn answered with nothing corrected or handed over (100%); no speed reported; typical wait 5.0 s; 0 hand-overs; no corrections.");
});

test("every correction the engine writes has words, and the window knows each ending", () => {
  const recorder = read("src-tauri/src/local_work_log.rs");
  const engine = read("src-tauri/src/engine.rs");
  const names = new Set([
    ...[...recorder.matchAll(/Drift::\w+(?:\(_\))? => "([a-z_]+)"/g)].map((match) => match[1]),
    ...[...recorder.matchAll(/self\.corrected\("([a-z_]+)"\)/g)].map((match) => match[1]),
    ...[...engine.matchAll(/work_log\.held\("([a-z_]+)"/g)].map((match) => match[1]),
  ]);
  assert.equal(names.size, 23, [...names].join(" "));
  assert.equal(correctionLabel("task_example"), "suggested a task change outside the request");
  assert.equal(correctionLabel("answer_only"), "suggested a command when asked for an answer without commands");
  assert.equal(correctionLabel("task_report"), "gave an unreadable task update");
  assert.equal(correctionLabel("missing_checkout"), "tried to pull updates outside a Git checkout");
  for (const name of names) assert.notEqual(correctionLabel(name), name.replace(/_/g, " "), `${name} has no wording`);
  const outcomes = recorder.match(/pub enum Outcome \{([\s\S]*?)\n\}/)[1].match(/^\s+[A-Z]\w+,/gm).map((line) => line.trim().replace(",", ""));
  assert.deepEqual(outcomes.map((name) => name.replace(/[A-Z]/g, (letter, at) => (at ? "_" : "") + letter.toLowerCase())), OUTCOMES.map((outcome) => outcome.id));
});

test("the work log is on by default, has its switch and window, and stays on this computer", () => {
  const config = read("src-tauri/src/config.rs");
  const lib = read("src-tauri/src/lib.rs");
  const api = read("src/api.ts");
  const demo = read("src/demo.ts");
  const app = read("src/App.tsx");
  const dialog = read("src/LocalAiPreferences.tsx");
  const panel = read("src/LocalWorkLog.tsx");
  const toggle = read("src/LocalWorkLogSwitch.tsx");
  assert.match(config, /#\[serde\(default = "yes"\)\]\s+pub local_work_log: bool,/);
  assert.match(config, /local_work_log: true,/);
  for (const [call, command] of [
    ["setLocalWorkLog", "set_local_work_log"], ["localWorkLog", "read_local_work_log"],
    ["clearLocalWorkLog", "clear_local_work_log"], ["openLocalWorkLogFolder", "open_local_work_log_folder"],
  ]) {
    assert.match(api, new RegExp(`${call}: .*invoke<[^>]+>\\("${command}"`));
    assert.match(demo, new RegExp(`${call}: async`));
    assert.match(lib, new RegExp(`^\\s+${command},$`, "m"));
  }
  // The switch sits with the other local-AI settings and says where the log goes and does not go.
  assert.match(app, /<LocalWorkLogSwitch\s+on=\{council\?\.local_work_log \?\? true\}/);
  assert.match(toggle, /Keep a work log for local AIs/);
  assert.match(toggle, /The log stays on this computer: it is never sent to an AI,\s+never synced to a linked computer, and not part of any export\./);
  assert.match(toggle, /Keys and tokens are masked, and no prompt is saved whole\./);
  // The window is reached from Local AIs, and clearing asks first.
  assert.match(dialog, /if \(showWorkLog\) return <LocalWorkLog onClose=/);
  assert.match(dialog, /Show the work log/);
  for (const label of ["Copy summary", "Open the log's folder", "Clear the log", "Keep the log"]) assert.ok(panel.includes(label), label);
  assert.match(panel, /Delete every logged turn from this computer\? This cannot be undone\./);
  // Only the engine, the provider code and the window's commands touch the log: nothing that
  // builds a prompt, talks to a linked computer or writes an export reads it.
  const sources = readdirSync(new URL("../src-tauri/src/", import.meta.url), { recursive: true })
    .map(String).filter((name) => name.endsWith(".rs") && name !== "local_trial_tests.rs");
  const users = sources.filter((name) => read(`src-tauri/src/${name}`).includes("local_work_log::")).map((name) => name.replaceAll("\\", "/")).sort();
  // The scorecard counts a turn's figures from it (`since`, which reads none of a turn's words),
  // and the log of cloud turns is kept in the same folder. Neither sends or exports anything.
  assert.deepEqual(users, ["apiagent.rs", "cloud_turn_log.rs", "engine.rs", "lib.rs", "scorecard.rs"]);
  assert.ok(!read("src-tauri/src/local_work_log.rs").match(/peer_sync|prompt::|\.send_|send_to/), "the log's own code builds no prompt and sends nothing");
});

test("the fixed reply shape is off by default, is wired to its switch, and promises only what was checked", () => {
  const config = read("src-tauri/src/config.rs");
  assert.match(config, /#\[serde\(default\)\]\s+pub local_shaped_replies: bool,/);
  assert.match(config, /local_shaped_replies: false,/);
  assert.match(read("src/api.ts"), /setLocalShapedReplies: .*invoke<void>\("set_local_shaped_replies"/);
  assert.match(read("src/demo.ts"), /setLocalShapedReplies: async/);
  assert.match(read("src-tauri/src/lib.rs"), /^\s+set_local_shaped_replies,$/m);
  assert.match(read("src/App.tsx"), /<LocalShapedRepliesSwitch\s+on=\{council\?\.local_shaped_replies \?\? false\}/);
  const panel = read("src/LocalShapedReplies.tsx");
  assert.match(panel, /Off unless you turn it on\./);
  assert.match(panel, /Commands need the same approval as\s+before\./);
  // It only writes text: a shaped command goes through the checks a command box goes through.
  const source = read("src-tauri/src/local_reply.rs");
  assert.ok(!source.match(/Command::new|spawn\(|runcmd::(run|execute|start)|approve\(/), "the shape runs and approves nothing");
});

test("local AIs think before they answer unless the person turns it off", () => {
  const config = read("src-tauri/src/config.rs");
  assert.match(config, /#\[serde\(default = "yes"\)\]\s+pub local_thinking: bool,/);
  assert.match(config, /local_thinking: true,/);
  assert.match(read("src/api.ts"), /setLocalThinking: .*invoke<void>\("set_local_thinking"/);
  assert.match(read("src/demo.ts"), /setLocalThinking: async/);
  assert.match(read("src-tauri/src/lib.rs"), /^\s+set_local_thinking,$/m);
  assert.match(read("src/App.tsx"), /<LocalThinkingSwitch\s+on=\{council\?\.local_thinking \?\? true\}/);
});

test("SwitchBlade shortcuts stay visible without improving a model's speed or success rate", () => {
  const direct = turn({ requests: 0, duration_ms: 0, super_harness: { direct: true, route: "math" } });
  const actual = turn({ duration_ms: 5400, super_harness: { direct: false, route: "code" } });
  assert.deepEqual(summarize([actual, direct]), summarize([actual]));
  assert.deepEqual(summarize([direct]), []);
  assert.equal(filterTurns([actual, direct], { model: "", outcome: "" }).length, 2);
});
