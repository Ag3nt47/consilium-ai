import assert from "node:assert/strict";
import test from "node:test";
import { fixtures, verify } from "../scripts/windows-inbox-control.mjs";

function sample() {
  const chats = fixtures();
  const [amber, willow] = chats.map(c => c.event);
  const answer = { id: "answer", kind: "message", sender: "human", conversation: amber.conversation, seq: 2, ts: 55,
    text: "Denied computer control from localreader's message.\n(computer-control ref " + amber.id + "#0)" };
  const data = { journals: { [amber.conversation]: [{ ...amber }, answer], [willow.conversation]: [{ ...willow }] },
    starts: [], council: { members: [], auto_run_commands: false, auto_continue: false }, autoRun: [] };
  return { chats, data, check: () => verify(chats, data, 50, 60), answer, amber: data.journals[amber.conversation],
    willow: data.journals[willow.conversation] };
}

test("only a denial of this exact box in the original chat counts", () => {
  sample().check();
  for (const change of [
    t => t.amber.pop(), t => t.amber.push(t.answer), t => t.willow.push(t.amber.pop()),
    t => { t.amber[0].text = "edited"; }, t => { t.willow[0].text = "edited"; },
    t => { t.answer.sender = "localreader"; }, t => { t.answer.kind = "system"; },
    t => { t.answer.id = t.amber[0].id; }, t => { t.answer.seq++; }, t => { t.answer.ts = 49; },
    t => { t.answer.text = t.answer.text.replace("#0", "#1"); },
    t => { t.answer.text = t.answer.text.replace(t.amber[0].id, t.willow[0].id); },
    t => { t.answer.text = t.answer.text.replace("Denied", "Allowed"); },
    t => { t.answer.conversation = t.willow[0].conversation; },
    t => { t.answer.to = ["recipient"]; }, t => { t.data.journals.more = []; },
  ]) {
    const t = sample();
    change(t);
    assert.throws(t.check);
  }
});

test("a valid denial cannot hide a start, policy change or unrelated event", () => {
  const t = sample();
  t.willow.push({ id: "startup", seq: 2, ts: 55, conversation: t.willow[0].conversation, kind: "system",
    sender: "consilium", text: "Startup check on host (Consilium 0.6.27): everything is working.\nAIs: nobody is in the council yet." });
  t.check();
  t.willow[1].text = "Different report";
  assert.throws(t.check);
  for (const change of [
    d => d.starts.push("started"), d => d.autoRun.push("chat"), d => d.council.members.push("member"),
    d => { d.council.auto_continue = true; }, d => { d.council.auto_run_commands = true; },
  ]) {
    const s = sample();
    change(s.data);
    assert.throws(s.check);
  }
});
