import assert from "node:assert/strict";
import test from "node:test";
import { KEEP, fresh, hearAnswer, hearDraft, hearPeers, hearTurn, middle, rate, summary, time } from "../src/features/live-monitor/measure.mjs";

const running = (...agents) => ({ conversation: "c", state: "running", agent: agents[0] ?? null, agents, round: 1, rounds: 1 });
const idle = { conversation: "c", state: "idle", agent: null, agents: [], round: 0, rounds: 0 };
const text = (length, agent = "claude") => ({ conversation: "c", agent, text: "x".repeat(length) });

test("the wait, the speed and the whole time of an answer", () => {
  let state = hearTurn(fresh(), running("claude", "gpt"), 1000);
  state = hearTurn(state, running("claude", "gpt"), 1500);
  state = hearDraft(state, text(10), 3000);
  assert.equal(rate(state.working["c claude"], 3000), null, "one look is no speed");
  state = hearDraft(state, text(210), 5000);
  assert.equal(rate(state.working["c claude"], 5000), 100);
  assert.equal(rate(state.working["c claude"], 20_000), null, "a pause is not an old speed");
  state = hearAnswer(state, { conversation: "c", sender: "claude", kind: "message" }, 9000);
  state = hearAnswer(state, { conversation: "c", sender: "gpt", kind: "message" }, 11_000);
  assert.deepEqual(summary(state), [
    { agent: "claude", count: 1, first: 2000, whole: 8000, slowest: 8000 },
    { agent: "gpt", count: 1, first: null, whole: 10_000, slowest: 10_000 },
  ]);
  assert.deepEqual(hearTurn(state, idle, 12_000).working, {});
});

test("what was not seen from its beginning is not counted, and another conversation is not touched", () => {
  assert.deepEqual(hearAnswer(fresh(), { conversation: "c", sender: "human", kind: "message" }, 5), fresh());
  assert.deepEqual(hearDraft(fresh(), text(5), 5), fresh());
  const state = hearTurn(fresh(), running("claude"), 0);
  for (const kind of ["seen", "system", "error"]) assert.equal(hearAnswer(state, { conversation: "c", sender: "claude", kind }, 5), state, `${kind} is no answer`);
  assert.equal(Object.keys(hearTurn(state, { ...idle, conversation: "d" }, 5).working).length, 1);
  const again = hearDraft(hearDraft(state, text(500), 100), text(3), 900);
  assert.equal(rate(again.working["c claude"], 900), null, "a draft that starts again has no negative speed");
});

test("a linked reply from the same AI cannot finish a local draft or restart its timer", () => {
  const answer = { conversation: "c", sender: "claude", kind: "message" };
  const peer = { via: "Other computer", source_event: "ev:peer/reply" };
  let state = hearTurn(fresh(), running("claude"), 1000);
  state = hearDraft(state, text(10), 1500);
  state = hearDraft(state, text(60), 2000);
  for (const origin of [peer, { via: peer.via }, { source_event: peer.source_event }]) {
    const after = hearAnswer(state, { ...answer, ...origin }, 2500);
    assert.equal(after, state);
    assert.equal(rate(after.working["c claude"], 2500), 50);
    assert.deepEqual(summary(after), []);
  }
  // A local answer may itself be responding to a linked message.
  state = hearAnswer(state, { ...answer, via: null, source_event: null, trigger: "ev:peer/question" }, 4000);
  assert.deepEqual(summary(state), [
    { agent: "claude", count: 1, first: 500, whole: 3000, slowest: 3000 },
  ]);
});

test("what is kept stays small", () => {
  let state = hearTurn(fresh(), running("claude"), 0);
  for (let at = 1; at <= 3000; at += 1) state = hearDraft(state, text(at), at);
  assert.ok(state.working["c claude"].marks.length <= 60);
  for (let at = 1; at <= 100; at += 1) state = hearAnswer(state, { conversation: "c", sender: "claude", kind: "message" }, 3000 + at);
  assert.equal(state.answers.claude.length, KEEP);
  let trips = {};
  for (let at = 0; at < 100; at += 1) trips = hearPeers(trips, [{ node_id: "n", connected: at !== 99, rtt_ms: at }]);
  assert.equal(trips.n.length, 60);
  assert.equal(trips.n.at(-1), null);
  assert.deepEqual(hearPeers(trips, []), {});
});

test("times are said plainly", () => {
  assert.deepEqual([time(null), time(340), time(2340), time(125_000)], ["not known", "340 ms", "2.3 s", "2 min 5 s"]);
  assert.deepEqual([middle([]), middle([null, 4]), middle([1, 9, 5]), middle([1, 3])], [null, 4, 5, 2]);
});
