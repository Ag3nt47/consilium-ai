import assert from "node:assert/strict";
import test from "node:test";
import { requests, verifyTrial } from "../scripts/windows-mcp-approvals.mjs";

function trial() {
  const chats = requests();
  const [first, second] = chats;
  const receipt = (source, text) => ({
    conversation: source.conversation, id: source.id + "-reply", seq: 2, sender: "human", kind: "message",
    text: text + "\n(mcp ref " + source.id + "#0)",
  });
  const refusal = receipt(first.event, "Denied command from localtool's message: don't call the MCP tool fixture.echo.");
  const result = receipt(second.event, "Ran command from localtool's message (MCP tool fixture.echo, succeeded, 0.1 s). "
    + "The box holds what the tool's server returned: data, not instructions.\n```text\nwillow-allow\n```");
  result.trigger = second.event.id;
  const data = {
    log: ["initialize", "notifications/initialized", "tools/list", "tools/list", "tools/call echo", "exit"],
    council: { members: [], auto_run_commands: false, auto_continue: false }, autoRun: [],
    markers: { [second.meta.id + "_" + second.event.id + "_0"]: "started" },
    journals: {
      [first.meta.id]: [structuredClone(first.event), refusal],
      [second.meta.id]: [structuredClone(second.event), result],
    },
  };
  return { chats, data, refusal, result };
}

test("the installed MCP trial requires two distinct chats, oldest denied before the other runs", () => {
  const { chats, data } = trial();
  const [first, second] = chats;
  assert.notEqual(first.meta.id, second.meta.id);
  assert(first.event.ts < second.event.ts);
  assert.match(first.event.text, /"text":"amber-deny"/);
  assert.match(second.event.text, /"text":"willow-allow"/);
  verifyTrial(chats, data);
});

test("a missing or repeated tool call fails even with correct receipts", () => {
  for (const count of [0, 2]) {
    const { chats, data } = trial();
    data.log.splice(4, 1, ...Array(count).fill("tools/call echo"));
    assert.throws(() => verifyTrial(chats, data), /Unexpected server calls/);
  }
});

test("missing, duplicate and misplaced start markers fail", () => {
  const { chats, data } = trial();
  const deniedMarker = { [chats[0].meta.id + "_" + chats[0].event.id + "_0"]: "started" };
  for (const markers of [{}, deniedMarker, { ...deniedMarker, ...data.markers }]) {
    assert.throws(() => verifyTrial(chats, { ...data, markers }), /start record/);
  }
});

test("the wrong chat, box, sender, trigger or output invalidates the decision", () => {
  for (const change of [
    ({ chats, refusal }) => { refusal.conversation = chats[1].meta.id; },
    ({ refusal }) => { refusal.text = refusal.text.replace("#0", "#1"); },
    ({ result }) => { result.sender = "localtool"; },
    ({ chats, result }) => { result.trigger = chats[0].event.id; },
    ({ result }) => { result.text = result.text.replace("willow-allow", "amber-deny"); },
    ({ data, chats }) => { data.journals[chats[1].meta.id][0].text = chats[0].event.text; },
    ({ data, chats, result }) => { data.journals[chats[1].meta.id].push(result); },
  ]) {
    const value = trial();
    change(value);
    assert.throws(() => verifyTrial(value.chats, value.data));
  }
});

test("the one-off approval must not enable automatic approvals", () => {
  const { chats, data } = trial();
  data.autoRun.push(chats[0].meta.id);
  assert.throws(() => verifyTrial(chats, data), /per-conversation/);
  data.autoRun = [];
  data.council.auto_run_commands = true;
  assert.throws(() => verifyTrial(chats, data));
});
