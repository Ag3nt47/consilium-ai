import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { answerTargets, badge, inboxSummary, itemKey, kindName, trayToolMatch, trayTools, waitedFor } from "../src/approval-inbox.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const item = (over = {}) => ({ kind: "command", event: "e1", index: 0, sender: "claude", ts: 0, text: "git status", label: "bash", risk: null, linked: false, ...over });

test("a terminal drawer cannot cover the inbox or briefing opened from the sidebar", () => {
  const layer = (css, selector) => {
    const start = css.indexOf(selector + " {");
    assert.ok(start >= 0, selector);
    const rule = css.slice(start, css.indexOf("}", start));
    return Number(/z-index:\s*(\d+)/.exec(rule)?.[1]);
  };
  const drawer = layer(read("src/features/kit/kit.css"), ".kit-drawer");
  for (const panel of ["approval-inbox", "catch-up"]) {
    const backdrop = layer(read(`src/${panel}.css`), `.modal-backdrop:has(> .${panel})`);
    assert.ok(backdrop > drawer, `${panel} layer ${backdrop} must be above drawer layer ${drawer}`);
  }
});

test("the summary counts everything, and never calls an unread chat empty", () => {
  const group = (items) => ({ conversation: "c", title: "Site", auto_run: false, items });
  assert.equal(inboxSummary(null), "Reading your conversations…");
  assert.equal(inboxSummary({ groups: [], total: 0, unread: 0 }), "Nothing is waiting for you.");
  assert.equal(inboxSummary({ groups: [group([item()])], total: 1, unread: 0 }), "1 waiting in 1 conversation");
  assert.equal(inboxSummary({ groups: [group([item()])], total: 140, unread: 2 }),
    "140 waiting in 1 conversation · the 1 that have waited longest are shown · 2 conversations couldn't be read");
  assert.match(inboxSummary({ groups: [], total: 0, unread: 1 }), /1 conversation couldn't be read/);
});

test("a request and a command of one message are different rows", () => {
  assert.notEqual(itemKey("c", item()), itemKey("c", item({ kind: "request" })));
  assert.notEqual(itemKey("c", item()), itemKey("d", item()));
  assert.equal(kindName("tool"), "Tool call");
  assert.deepEqual([badge(0), badge(7), badge(120)], ["", "7", "99+"]);
  assert.deepEqual([waitedFor(0, 30_000), waitedFor(0, 600_000), waitedFor(0, 7_300_000)], ["just now", "10 min", "2 h"]);
});

test("an answer goes to the AI that asked, or to everyone when it is not a member here", () => {
  assert.deepEqual(answerTargets(item(), ["claude", "gpt"]), { to: ["claude"], useLocalFallback: false });
  assert.deepEqual(answerTargets(item({ sender: "gone" }), ["claude", "gpt"]), { to: ["claude", "gpt"], useLocalFallback: false });
  assert.deepEqual(answerTargets(item({ linked: true }), ["claude"]), { to: ["claude"], useLocalFallback: false });
  assert.deepEqual(answerTargets(item({ linked: true }), []), { to: [], useLocalFallback: true });
});

test("the inbox answers only through the commands the cards use, and never window control", () => {
  const app = read("src/App.tsx");
  const body = app.slice(app.indexOf("function decideWaiting("), app.indexOf("// A custom response resolves the request"));
  for (const call of ["api.send(", "api.runMcpCall(", "api.denyMcpCall(", "api.runCommand("]) assert.ok(body.includes(call), call);
  assert.ok(!body.includes("runComputerControl"));
  assert.ok(body.includes('item.kind !== "command") return Promise.reject'));
  // What is run is named by its message and place; its text is never sent back to be run.
  assert.ok(!/runCommand\([^)]*text/.test(body) && !/runMcpCall\([^)]*text/.test(body));
  const inbox = read("src-tauri/src/approvals.rs");
  assert.ok(!/run_block|run_call\(|deny_call\(|\.append\(|send_/.test(inbox), "the back end's list only lists");
  assert.match(read("src-tauri/src/lib.rs"), /^ {12}waiting_approvals,$/m);
});

test("counts include chats cut entirely from the visible list", () => {
  assert.match(inboxSummary({ groups: [{ items: [item()] }], total: 120, conversations: 4, unread: 0 }),
    /^120 waiting in 4 conversations/);
});

test("tray reviews keep the exact local tool, conversation and fence position", () => {
  const call = item({ kind: "tool", label: "files / list", text: "{}", index: 2 });
  const group = { conversation: "a", title: "First", items: [item(), call] };
  const other = { conversation: "b", items: [item({ ...call, linked: true })] };
  const waiting = { groups: [group, other] };
  const reviews = trayTools(waiting, "a");
  assert.deepEqual([...reviews.keys()], ["e1#2"]);
  assert.equal(reviews.get("e1#2").group, group);
  assert.equal(reviews.get("e1#2").item, call);
  const event = { conversation: "a", sender: call.sender, ts: call.ts, kind: "message", id: "e1" };
  const fence = { lang: "mcp", closed: true };
  assert.equal(trayToolMatch(reviews, event, 2, fence).item, call);
  for (const change of [{ via: "Mac" }, { source_event: "forwarded" }, { kind: "system" },
    { conversation: "b" }, { ts: 1 }, { sender: "other" }, { id: "another" }]) {
    assert.equal(trayToolMatch(reviews, { ...event, ...change }, 2, fence), null);
  }
  assert.equal(trayToolMatch(reviews, event, 1, fence), null);
  assert.equal(trayToolMatch(reviews, event, 2, { ...fence, closed: false }), null);
  assert.equal(trayToolMatch(reviews, event, 2, { ...fence, lang: "bash" }), null);
  for (const name of [null, "b", "other"]) assert.equal(trayTools(waiting, name), null);
  assert.equal(trayTools(null, "a"), null);
  assert.equal(trayTools({ groups: [group, group] }, "a"), null);
  for (const items of [[call, call], [{ ...call, text: "" }], [{ ...call, label: "" }], [item()]]) {
    assert.equal(trayTools({ groups: [{ ...group, items }] }, "a"), null);
  }
});
