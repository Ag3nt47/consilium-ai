import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { conditionsOf, missionStatus, proofText, tookText, undoneText, undoQuestion } from "../src/mission.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("conditions are read one a line, without the bullets people type", () => {
  assert.deepEqual(conditionsOf("- The page exists\r\n2. npm test passes\n\n  * Works on a phone \n3D view opens"),
    ["The page exists", "npm test passes", "Works on a phone", "3D view opens"]);
});

test("a mission that waits for the person says so before anything else", () => {
  const mission = { state: "working" };
  assert.equal(missionStatus(mission, { busy: true, waiting: 2 }).text, "Needs you: 2 waiting");
  assert.equal(missionStatus(mission, { busy: true }).text, "Working");
  assert.match(missionStatus(mission).text, /^Paused/);
  assert.equal(missionStatus({ state: "gaps" }, { waiting: 2 }).text, "Ended with something missing");
});

test("an AI's word is never shown as proof", () => {
  assert.equal(proofText({ kind: "command", command: "npm test" }).tone, "good");
  const word = proofText({ kind: "stated", text: "I looked" });
  assert.ok(word.tone !== "good" && word.text.startsWith("Not checked"));
  assert.equal(proofText({ kind: "missing", why: "no proof was given" }).tone, "bad");
});

test("undo says what it will not do before it is pressed", () => {
  const text = undoQuestion({ files: 1, commits: ["abc Make"] });
  assert.match(text, /^Put 1 file back/);
  assert.match(text, /commit stays in the Git history/);
  assert.match(text, /such as a push/);
  assert.equal(undoneText({ restored: ["a"], kept: ["b"] }), "Undone: 1 file put back. 1 file edited since left as they are: b.");
  assert.deepEqual([tookText(5_000), tookText(125 * 60_000)], ["under a minute", "2 h 5 min"]);
});

test("a mission turns nothing on and approves nothing", () => {
  const rust = read("src-tauri/src/mission.rs");
  for (const call of ["auto_run::set", "set_auto_run", "runcmd::run", "mark_started", "note_for_idle_auto_continue"]) assert.ok(!rust.includes(call), call);
  // The project's own checks run by themselves only where commands do.
  assert.ok(rust.indexOf("!crate::auto_run::is_on(") < rust.indexOf("work_check::run("));
  const panel = read("src/MissionPanel.tsx");
  assert.ok(!/runCommand|setAutoRun|setChatAutoRun/.test(panel));
});
