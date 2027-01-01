import assert from "node:assert/strict";
import test from "node:test";
import { conversationSyncBadge, createConversationSyncReader } from "../src/conversation-sync.mjs";

const shared = (connected, synced) => ({ shared: true, connected, synced });
const ready = { chat: shared(true, true) };
const behind = { chat: shared(true, false) };
const deferred = () => {
  let resolve;
  let reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
};

test("only shared, actively connected and reconciled chats receive the green check", () => {
  for (const connected of [false, true]) {
    for (const synced of [false, true]) {
      const badge = conversationSyncBadge(shared(connected, synced));
      assert.equal(badge.state === "synced", connected && synced);
      assert.equal(badge.mark, connected && synced ? "✓" : "✕");
    }
  }
  assert.equal(conversationSyncBadge(undefined), null);
  assert.equal(conversationSyncBadge({ shared: false, connected: true, synced: true }), null, "local chats keep their usual row");
});

test("disconnects, known gaps and unavailable evidence have distinct accessible explanations", () => {
  const offline = conversationSyncBadge(shared(false, true));
  assert.match(offline.label, /disconnected/);
  assert.match(offline.reason, /reconnect/);
  const gap = conversationSyncBadge(shared(true, false));
  assert.match(gap.label, /out of sync/);
  assert.match(gap.reason, /same messages, files and title/);
  const unknown = conversationSyncBadge(shared(true, true), false);
  assert.equal(unknown.state, "unavailable");
  assert.equal(unknown.mark, "✕");
  assert.match(unknown.reason, /could not be verified/);
  assert.notEqual(conversationSyncBadge(shared(true, "true")).state, "synced", "truthy missing or malformed evidence is insufficient");
});

test("failed reads preserve the shared bubble and remove its green check", async () => {
  let fail = false;
  const reports = [];
  const reader = createConversationSyncReader(async () => {
    if (fail) throw new Error("backend unavailable");
    return ready;
  }, (snapshot) => reports.push(snapshot));
  try {
    await reader.refresh();
    fail = true;
    await reader.refresh();
    const latest = reports.at(-1);
    assert.equal(latest.statuses, ready);
    assert.equal(latest.verified, false);
    assert.equal(conversationSyncBadge(latest.statuses.chat, latest.verified).state, "unavailable");
  } finally { reader.stop(); }
});

test("successful empty replies retain previously shared identity as red until fresh evidence returns", async () => {
  let response = ready;
  let latest;
  const reader = createConversationSyncReader(async () => response, (snapshot) => { latest = snapshot; });
  try {
    await reader.refresh();
    assert.equal(conversationSyncBadge(latest.statuses.chat, latest.verified).state, "synced");
    response = {};
    for (let attempt = 0; attempt < 2; attempt++) {
      await reader.refresh();
      assert.equal(latest.statuses.chat.shared, true);
      assert.equal(latest.statuses.chat.verified, false);
      const badge = conversationSyncBadge(latest.statuses.chat, latest.verified);
      assert.equal(badge.state, "unavailable");
      assert.equal(badge.mark, "✕");
      assert.equal(conversationSyncBadge(latest.statuses.local, latest.verified), null);
    }
    response = ready;
    await reader.refresh();
    assert.equal(conversationSyncBadge(latest.statuses.chat, latest.verified).state, "synced");
  } finally { reader.stop(); }
});

test("partial replies verify only included chats, and only explicit shared:false removes a known bubble", async () => {
  let response = { ...ready, other: shared(true, true) };
  let latest;
  const reader = createConversationSyncReader(async () => response, (snapshot) => { latest = snapshot; });
  try {
    await reader.refresh();
    response = ready;
    await reader.refresh();
    assert.equal(conversationSyncBadge(latest.statuses.chat, latest.verified).state, "synced");
    assert.equal(conversationSyncBadge(latest.statuses.other, latest.verified).state, "unavailable");
    response = { ...ready, other: { shared: false, connected: false, synced: false } };
    await reader.refresh();
    assert.equal(conversationSyncBadge(latest.statuses.other, latest.verified), null);
    response = {};
    await reader.refresh();
    assert.equal(latest.statuses.other, undefined, "the explicit local status is not pinned as shared later");
  } finally { reader.stop(); }
});

test("overlapping polls coalesce into one follow-up read", async () => {
  const pending = deferred();
  let reads = 0;
  const reports = [];
  const reader = createConversationSyncReader(() => ++reads === 1 ? pending.promise : Promise.resolve(behind), (snapshot) => reports.push(snapshot));
  try {
    const first = reader.refresh();
    await reader.refresh();
    await reader.refresh();
    assert.equal(reads, 1);
    pending.resolve(ready);
    await first;
    assert.equal(reads, 2);
    assert.equal(reports.at(-1).statuses, behind);
  } finally { reader.stop(); }
});

test("a sync-change notification prevents an older in-flight reply from turning the row green", async () => {
  const pending = deferred();
  let reads = 0;
  const reports = [];
  const reader = createConversationSyncReader(() => {
    reads++;
    return reads === 2 ? pending.promise : Promise.resolve(reads === 1 ? ready : behind);
  }, (snapshot) => reports.push(snapshot));
  try {
    await reader.refresh();
    const oldRead = reader.refresh();
    await reader.invalidate();
    assert.equal(reports.at(-1).verified, false, "a reconnect immediately invalidates old reconciliation evidence");
    const afterChange = reports.length;
    pending.resolve(ready);
    await oldRead;
    assert.deepEqual(reports.slice(afterChange), [{ statuses: behind, verified: true }]);
    assert.equal(conversationSyncBadge(reports.at(-1).statuses.chat).state, "syncing");
  } finally { reader.stop(); }
});

function manualTimers() {
  const timers = new Map();
  let nextTimer = 0;
  return {
    setTimer(fn) { const id = ++nextTimer; timers.set(id, fn); return id; },
    clearTimer(id) { timers.delete(id); },
    expire() {
      assert.equal(timers.size, 1);
      [...timers.values()][0]();
    },
    get size() { return timers.size; },
  };
}

test("a reconnect during a stalled read gets one fresh check at timeout, without another poll", async () => {
  const timers = manualTimers();
  const stale = deferred();
  const reports = [];
  let reads = 0;
  const reader = createConversationSyncReader(() => {
    reads++;
    return reads === 2 ? stale.promise : Promise.resolve(reads === 1 ? ready : behind);
  }, (snapshot) => reports.push(snapshot), timers);
  try {
    await reader.refresh();
    const request = reader.refresh();
    await reader.invalidate();
    await reader.invalidate();
    await reader.refresh();
    assert.equal(reads, 2);
    assert.equal(reports.at(-1).verified, false);
    timers.expire();
    await request;
    assert.equal(reads, 3, "a timeout must preserve the queued sync change");
    assert.equal(timers.size, 0);
    assert.deepEqual(reports.filter((row) => row.verified).map((row) => row.statuses), [ready, behind]);
    const count = reports.length;
    stale.resolve(ready);
    await Promise.resolve();
    assert.equal(reports.length, count, "the pre-reconnect response cannot restore the green badge");
  } finally { reader.stop(); }
});

test("a lost status read expires green evidence, allows recovery and discards its late reply", async () => {
  const pending = deferred();
  const timers = manualTimers();
  let reads = 0;
  const reports = [];
  const reader = createConversationSyncReader(() => {
    reads++;
    return reads === 2 ? pending.promise : Promise.resolve(reads === 1 ? ready : behind);
  }, (snapshot) => reports.push(snapshot), timers);
  try {
    await reader.refresh();
    const oldRead = reader.refresh();
    await reader.refresh();
    timers.expire();
    await oldRead;
    assert.equal(reads, 2, "ordinary polls cannot sustain a timeout retry loop");
    assert.equal(timers.size, 0);
    assert.equal(reports.at(-1).verified, false);
    const afterTimeout = reports.length;
    await reader.refresh();
    assert.equal(reads, 3, "a fresh poll succeeds even though the timed-out IPC never settled");
    assert.deepEqual(reports.slice(afterTimeout), [{ statuses: behind, verified: true }]);
    pending.resolve(ready);
    await Promise.resolve();
    assert.deepEqual(reports.slice(afterTimeout), [{ statuses: behind, verified: true }]);
  } finally { reader.stop(); }
});

test("unmounting ignores an in-flight reply and its queued follow-up", async () => {
  const pending = deferred();
  let reads = 0;
  const reports = [];
  const reader = createConversationSyncReader(() => { reads++; return pending.promise; }, (snapshot) => reports.push(snapshot));
  const request = reader.refresh();
  await reader.refresh();
  reader.stop();
  pending.resolve(ready);
  await request;
  assert.equal(reads, 1);
  assert.deepEqual(reports, []);
});
