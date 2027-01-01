import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { answerLaunch, launchQuestion } from "../src/phone-launch.mjs";

const request = { id: "request-1", target: "terminal", expires_ms: 12000 };
const now = () => 11000;

test("only live requests for the three fixed desktop actions can be reviewed", () => {
  assert.match(launchQuestion(request, now()), /terminal/);
  assert.match(launchQuestion({ ...request, target: "vscode" }, now()), /Visual Studio Code/);
  assert.match(launchQuestion({ ...request, target: "dashboard" }, now()), /Consilium window to the front/);
  for (const change of [
    { id: "" }, { id: 4 }, { target: "code" }, { target: "constructor" }, { target: "__proto__" },
    { target: "terminal --command" }, { target: "https://example.com" }, { expires_ms: null }, { expires_ms: now() },
    { expires_ms: now() - 1 }, { expires_ms: Infinity }, { expires_ms: "12000" },
  ]) assert.equal(launchQuestion({ ...request, ...change }, now()), null);
  assert.equal(launchQuestion(null, now()), null);
});

test("an explicit decision passes only the reviewed ID and boolean to the desktop", async () => {
  const calls = [];
  for (const approve of [true, false]) {
    const withExtra = { ...request, path: "/unrelated", args: ["--extra"] };
    const result = await answerLaunch(withExtra, approve, async () => ({ ...withExtra }), () => true,
      async (args) => { calls.push(args); return "Done"; }, now);
    assert.equal(result, "Done");
  }
  assert.deepEqual(calls, [{ id: request.id, approve: true }, { id: request.id, approve: false }]);
});

test("replacement, expiry, dismissal and a failed read all leave the request unanswered", async () => {
  for (const fresh of [null, { ...request, id: "other" }, { ...request, target: "vscode" }, { ...request, expires_ms: 13000 }]) {
    for (const choice of [true, false]) {
      assert.equal(await answerLaunch(request, choice, async () => fresh, () => true, assert.fail, now), null);
    }
  }
  let time = now();
  assert.equal(await answerLaunch(request, true, async () => { time = request.expires_ms; return request; }, () => true, assert.fail, () => time), null);
  let active = true;
  assert.equal(await answerLaunch(request, true, async () => { active = false; return request; }, () => active, assert.fail, now), null);
  await assert.rejects(answerLaunch(request, true, async () => { throw Error("unavailable"); }, () => true, assert.fail, now), /unavailable/);
  assert.equal(await answerLaunch(request, "yes", assert.fail, () => true, assert.fail, now), null);
});

test("the main desktop alone mounts the confirmation and refreshes through the engine topic", () => {
  const read = (file) => readFileSync(new URL("../src/" + file, import.meta.url), "utf8");
  assert.match(read("App.tsx"), /IN_APP && getCurrentWebview\(\).label === "main" && <PhoneLaunch \/>/);
  assert.match(read("api.ts"), /const IN_APP = IN_SHELL && !DEMO_TOUR/);
  assert.match(read("PhoneLaunch.tsx"), /useEngine\(read, "phone-launch-changed"/);
  assert.doesNotMatch(read("QuickPrompt.tsx"), /PhoneLaunch|phone_launch/);
});
