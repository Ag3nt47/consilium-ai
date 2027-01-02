import assert from "node:assert/strict";
import test from "node:test";
import { modelReply, verifyTrial } from "../scripts/windows-agent-shed.mjs";

const body = (prompt, system = "") => ({ model: "shedpilot", messages: [
  { role: "system", content: system }, { role: "user", content: prompt },
] });
const system = "Report the tag from the project notes. Tool access: Chat.";
const prompt = "Release tag: finch-01234567\n\nCurrent task:\nFind the release tag.";

test("the specialist must derive one matching result from project notes under chat access", () => {
  assert.equal(modelReply(body(prompt, system), "specialist"), "Next release is finch-01234567.");
  assert.equal(modelReply(body(prompt.replace("01234567", "abcdef98"), system), "specialist"), "Next release is finch-abcdef98.");
  for (const input of [body(prompt), body(prompt, system.replace("Chat", "Edit")), body(prompt + "\n" + prompt, system),
    body(prompt.split("\n").slice(1).join("\n"), system), body(prompt.replace("Find", "Invent"), system)]) {
    assert.throws(() => modelReply(input, "specialist"));
  }
});

test("the caller needs an offered role before it can delegate", () => {
  const ask = "Delegate the release check to our Release Reader specialist.";
  assert.throws(() => modelReply(body(ask), "delegate"));
  const output = modelReply(body("- Release Reader: Checks the release tag\n" + ask), "delegate");
  assert.deepEqual(JSON.parse(output.slice("SPECIALIST: ".length)), {
    role: "Release Reader", task: "Find the release tag.", provider: "shedpilot",
  });
});

function receipt() {
  const blueprint = { role: "Release Reader", model_tier: "balanced", tool_allowlist: [], memory_scopes: ["project"],
    system_prompt: "Report the tag from the project notes.", voice_id: "", stereo_pan: 0 };
  const chat = "fixture";
  const provider = "shedpilot";
  const request = "create the agent Release Reader, as shedpilot proposed above";
  const summary = "Next release is finch-01234567.";
  const title = "Release Reader specialist (shedpilot)";
  const row = (seq, sender, text, kind = "message") => ({ conversation: chat, seq, id: "event" + seq, sender, text, kind });
  return {
    chat, tag: "finch-01234567", calls: ["propose", "delegate", "specialist"], answered: "event3",
    journal: [
      row(1, provider, modelReply(body("Propose a specialist agent to read release tags."), "propose")),
      { ...row(2, "consilium", request), requests: [request] },
      row(3, "human", "Approved: " + request),
      row(4, "human", "Delegate the release check to our Release Reader specialist."),
      row(5, "consilium", title + " started a task in an isolated worktree (turn 1).", "system"),
      { ...row(6, provider, "", "seen"), usage: { total_tokens: 17 } },
      row(7, "consilium", title + " completed its task and is reusable.\n\n" + summary, "system"),
      row(8, provider, "The Release Reader specialist completed its request. Its report is posted above."),
    ],
    shed: { agents: [{ origin: provider, retired: false, versions: [{ version: 1, blueprint }] }] },
    roster: {
      delegated: [{ conversation: chat, generation: "event4" }],
      specialists: [{ blueprint, provider, task: "Find the release tag.", conversation: chat, status: "idle",
        turn_count: 1, summary, last_error: null }],
    },
  };
}

test("one approved task links the role, conversation, receipts and project result", () => {
  assert.equal(verifyTrial(receipt()).summary, "Next release is finch-01234567.");
});

test("missing, repeated, altered and out-of-order evidence fails the installed check", () => {
  for (const change of [
    r => r.calls.pop(), r => r.calls.push("specialist"), r => { r.answered = "event4"; },
    r => { r.journal[2].text = "Denied"; }, r => { r.journal[5].usage.total_tokens++; },
    r => { r.journal[6].conversation = "other"; }, r => { r.journal[7].seq = 5; },
    r => { r.journal.push(r.journal[6]); }, r => { r.tag = "finch-abcdef98"; },
    r => { r.roster.delegated[0].generation = "event3"; }, r => { r.roster.specialists[0].turn_count++; },
    r => { r.roster.specialists[0].status = "active"; }, r => { r.roster.specialists[0].summary = "done"; },
    r => { r.shed.agents[0].retired = true; }, r => r.shed.agents[0].versions[0].blueprint.tool_allowlist.push("edit"),
  ]) {
    const copy = receipt();
    change(copy);
    assert.throws(() => verifyTrial(copy));
  }
});
