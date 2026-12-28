// The request scans keep each message's REQUEST and WITHDRAW lines beside the message
// (`requestLines` in src/App.tsx). These tests hold that to the answer of the scans as they were
// before, which cut every message into lines on every call (tests/fixtures/request-scan-plain.mjs).
//
// The cost on a large sample, which is a measurement and not a check, is printed by:
//   CONSILIUM_MEASURE=1 node --test tests/request-scan-cache.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { stripTypeScriptTypes } from "node:module";
import { peerCloudReviewProof } from "../src/peer-review-proof.mjs";
import { plainRequestScan } from "./fixtures/request-scan-plain.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const functions = [
  "requestKey", "requestWords", "withdraws", "requiresHumanApproval", "requestText", "requestLines",
  "localAutoApprovalSignature", "answeredRequests", "pendingRequests",
];
const source = stripTypeScriptTypes(functions.map((name) => {
  const declaration = app.match(new RegExp("^function " + name + "\\([\\s\\S]*?^}$", "m"));
  assert.ok(declaration, "Missing " + name + " in App.tsx");
  return declaration[0];
}).join("\n"));

const STALE_AFTER_MS = 60_000;
const NOW = 10_000_000;
const clock = { now: () => NOW };

/** The scans of App.tsx in a world of their own, with a count of how often a text was cut into lines. */
function kept() {
  return runInNewContext(
    `let cuts = 0;
     const cut = String.prototype.split;
     String.prototype.split = function (...how) { cuts += 1; return cut.apply(this, how); };
     ${source}
     ({ localAutoApprovalSignature, answeredRequests, pendingRequests, cuts: () => cuts });`,
    { STALE_AFTER_MS, Date: clock, peerCloudReviewProof },
  );
}
const plain = plainRequestScan({ STALE_AFTER_MS, Date: clock, peerCloudReviewProof });

/** A small repeatable source of chance, so a failure names the seed that reproduces it. */
function chance(seed) {
  let state = seed >>> 0;
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
  const below = (count) => Math.floor(next() * count);
  return { next, below, pick: (from) => from[below(from.length)], maybe: (odds) => next() < odds };
}

// Few wordings, so the same request is asked twice, answered once, withdrawn by another AI.
const WORDINGS = [
  "continue?", "May I change the pager file now?", "Run the long test suite, please.",
  "[HUMAN_ONLY] Install a driver?", "INSTALL_COMMAND_JSON: {\"program\":\"x\"}", "Delete the old build folder",
];
const AIS = ["claude", "gpt", "qwen"];
const ORIGIN = "11111111-1111-4111-8111-111111111111";

/** One line of an AI's message: prose, a request in one of its spellings, or a withdrawal. */
function line(random) {
  const wording = random.pick(WORDINGS);
  return random.pick([
    () => "The loop stops one page early because the count is rounded down.",
    () => "",
    () => `REQUEST: ${wording}`,
    () => `REQUEST: ${wording}`,
    () => `  request:   ${wording}  `,
    () => `Request: ${wording}\r`,
    () => "REQUEST:",
    () => "REQUEST:    ",
    () => `I would ask REQUEST: ${wording} but not on its own line`,
    () => `WITHDRAW: ${wording}`,
    () => `withdraw: ${wording.slice(0, 14)}`,
    () => "WITHDRAW: all",
    () => "WITHDRAW:   ",
    () => `> REQUEST: ${wording}`,
  ])();
}

let made = 0;
/** One event of a conversation: an AI's message, the human's answer, or one of Consilium's receipts. */
function event(random, earlier) {
  made += 1;
  const id = `event-${made}`;
  const ts = random.maybe(0.2) ? NOW - STALE_AFTER_MS - 1 - random.below(1000) : NOW - random.below(1000);
  const base = { id, seq: made, ts, to: [], via: null, kind: "message" };
  const wording = random.pick(WORDINGS);
  const asked = earlier.filter((one) => AIS.includes(one.sender));
  const target = asked.length ? random.pick(asked) : null;
  const shape = random.below(12);
  if (shape <= 5) {
    const text = Array.from({ length: 1 + random.below(6) }, () => line(random)).join(random.maybe(0.2) ? "\r\n" : "\n");
    // What the backend read as this message's requests: usually right, sometimes absent, sometimes not.
    const read = text.split(/\r?\n/).flatMap((one) => {
      const request = /^\s*REQUEST:\s*(\S.*)$/i.exec(one)?.[1].trim();
      return request ? [request] : [];
    });
    const requests = random.pick([read, read, read, undefined, read.slice(1), [...read].reverse()]);
    const linked = random.maybe(0.25);
    return {
      ...base, sender: random.pick(AIS), kind: random.maybe(0.1) ? "error" : "message", text, requests,
      via: linked ? "Other PC" : null,
      source_event: linked ? `ev:${ORIGIN}/source-${made}` : random.maybe(0.05) ? `ev:${ORIGIN}/copied-${made}` : undefined,
    };
  }
  if (shape <= 7) {
    const answer = random.pick([`Approved: ${wording}`, `Denied: ${wording}`, `Response to request: ${wording}\nYes, but only the first.`, "go on", `approved: ${wording}\n`]);
    return { ...base, sender: "human", text: answer };
  }
  if (shape === 8) {
    const refs = target ? [[target.id, random.below(3)]] : [["nothing", 0]];
    return {
      ...base, sender: "consilium", kind: "system", to: random.maybe(0.3) ? [random.pick(AIS)] : [],
      text: random.maybe(0.5)
        ? ["Auto-continue: auto-approved:", `Approved: ${wording}`, `Auto-approval request refs: ${JSON.stringify(refs)}`].join("\n")
        : ["Auto-continue: auto-approved:", `Approved: ${wording}`].join("\n"),
    };
  }
  if (shape === 9) {
    const item = { event_id: target?.id ?? "nothing", index: random.below(3), kind: "request", sender: target?.sender ?? "claude" };
    return {
      ...base, sender: "consilium", kind: "system",
      text: "Cloud review outcome: " + JSON.stringify({ item, action: random.pick(["approve", "deny"]), completed: random.maybe(0.8) }),
    };
  }
  if (shape === 10) {
    const linked = earlier.filter((one) => one.via && one.source_event);
    const from = linked.length ? random.pick(linked).source_event : `ev:${ORIGIN}/none`;
    return {
      ...base, sender: "consilium", kind: "system", via: "Other PC", source_event: `ev:${ORIGIN}/receipt-${made}`,
      text: ["Auto-continue: auto-approved:", `Approved: ${wording}`, `Peer auto-approval request refs: ${JSON.stringify([[from, random.below(2)]])}`].join("\n"),
    };
  }
  return { ...base, sender: random.pick(AIS), kind: "seen", text: "" };
}

/** Everything the three scans say about these events, in a form two worlds can be compared in. */
function answers(scan, events, random) {
  const answered = scan.answeredRequests(events);
  const floors = [null, 0, events.length ? events[random.below(events.length)].seq : 3, made + 1];
  const pending = floors.map((floor) => Array.from(scan.pendingRequests(events, answered, floor)));
  const waiting = pending[1];
  const members = random.maybe(0.5) ? AIS.slice(0, 2) : undefined;
  // Through text and back: what one world made is not, to a strict comparison, what the other made.
  return JSON.parse(JSON.stringify({
    answered: Array.from(answered).sort(),
    pending,
    wake: [
      scan.localAutoApprovalSignature(events, waiting, true),
      scan.localAutoApprovalSignature(events, waiting, true, ["gpt"], members),
      scan.localAutoApprovalSignature(events, waiting.slice(1), true, [], members),
      scan.localAutoApprovalSignature(events, waiting, false),
    ],
  }));
}

test("the kept request lines give the same answers as cutting every message again", () => {
  for (let seed = 1; seed <= 60; seed++) {
    const fast = kept();
    let events = [];
    const random = chance(seed);
    for (let step = 0; step < 90; step++) {
      const move = random.below(20);
      const at = events.length ? random.below(events.length) : 0;
      if (move <= 11 || !events.length) {
        // A new event arrives. The list is a new one each time, as the window's is.
        events = [...events, event(random, events)];
      } else if (move <= 13) {
        // The same message with other words: a recovered file, or a peer's corrected copy.
        events = events.map((one, index) => index === at ? { ...one, text: `${one.text}\n${line(random)}` } : one);
      } else if (move === 14) {
        // Its words changed in place. Nothing in the window does this; the kept lines must not rely on that.
        events[at].text = Array.from({ length: 1 + random.below(4) }, () => line(random)).join("\n");
        events = [...events];
      } else if (move === 15) {
        // What the backend read as its requests arrives later, on the same message.
        events[at].requests = random.maybe(0.5) ? undefined : [random.pick(WORDINGS)];
        events = [...events];
      } else if (move === 16) {
        events = events.filter((_, index) => index !== at);
      } else if (move === 17) {
        // A late event sorted into the middle moves others without changing them.
        const moved = events[at];
        events = events.filter((_, index) => index !== at);
        events.splice(random.below(events.length + 1), 0, moved);
      } else if (move === 18) {
        // Another conversation opened and this one again: the same events as new objects.
        events = events.map((one) => ({ ...one }));
      }
      // The same choices for both, so they are asked exactly the same questions.
      const asked = random.next() * 2 ** 32;
      const got = answers(fast, events, chance(asked));
      const want = answers(plain, events, chance(asked));
      assert.deepEqual(got, want, `seed ${seed}, step ${step}, move ${move}`);
    }
  }
});

test("the sample makes the scans answer, wait, withdraw and wake", () => {
  // Without this the comparison above could pass on events that never reach the code it checks.
  const seen = { approved: 0, denied: 0, responded: 0, withdrawn: 0, pending: 0, wake: 0 };
  for (let seed = 1; seed <= 60; seed++) {
    const random = chance(seed);
    let events = [];
    for (let step = 0; step < 60; step++) events = [...events, event(random, events)];
    const answered = plain.answeredRequests(events);
    for (const how of answered.values()) seen[how] += 1;
    const waiting = plain.pendingRequests(events, answered, 0);
    seen.pending += waiting.length;
    seen.wake += plain.localAutoApprovalSignature(events, waiting, true) ? 1 : 0;
  }
  for (const [what, count] of Object.entries(seen)) assert.ok(count > 20, `${what} happened only ${count} times`);
});

test("a message is cut into lines once, however often the scans run", () => {
  const fast = kept();
  const random = chance(7);
  const events = Array.from({ length: 200 }, (_, index) => ({
    id: `m${index}`, seq: index + 1, ts: NOW, to: [], via: null, kind: "message", sender: random.pick(AIS),
    text: `${line(random)}\nREQUEST: ${random.pick(WORDINGS)}\n${line(random)}`,
  }));
  const scan = (list) => {
    const answered = fast.answeredRequests(list);
    const waiting = fast.pendingRequests(list, answered, 0);
    fast.localAutoApprovalSignature(list, waiting, true);
  };
  scan(events);
  assert.equal(fast.cuts(), events.length, "three scans, one cut for each message");
  scan([...events]);
  assert.equal(fast.cuts(), events.length, "a second pass cuts nothing");
  const next = { ...events[0], id: "new", seq: 201, text: "REQUEST: one more?" };
  scan([...events, next]);
  assert.equal(fast.cuts(), events.length + 1, "a new message is the only one cut");
  events[3].text = "WITHDRAW: all";
  scan([...events, next]);
  assert.equal(fast.cuts(), events.length + 2, "a message whose words changed is cut again");
  scan(events.map((one) => ({ ...one })));
  assert.equal(fast.cuts(), 2 * events.length + 2, "the same words as other objects are other messages");
});

/** A conversation of the size the cost was first measured at: 5 in 8 events are long AI messages. */
function largeSample(count) {
  const paragraph = "The loop stops one page early because the count is rounded down before the remainder is added. ";
  const body = Array.from({ length: 60 }, (_, index) => paragraph + index).join("\n");
  const output = "test pager::last_page ... ok\n".repeat(40);
  const events = [];
  for (let index = 0; index < count; index++) {
    const agent = AIS[index % 3];
    const base = { id: `e${index}`, seq: index + 1, ts: NOW - 1, to: [], via: null, kind: "message", sender: agent };
    const kind = index % 8;
    if (kind === 0) events.push({ ...base, sender: "human", text: "Fix the pager so the last page is shown." });
    else if (kind === 3) events.push({ ...base, kind: "seen", text: "" });
    else if (kind === 4) events.push({ ...base, sender: "human", to: [agent], text: "Command output:\n" + output });
    else if (kind === 5) events.push({ ...base, text: `${body}\nREQUEST: May I change file ${index}?`, requests: [`May I change file ${index}?`] });
    else if (kind === 6) events.push({ ...base, sender: "consilium", kind: "system", text: "Tasks: Claude took #1 Fix the pager; finished #2 Write the test. Progress: 3 of 7 done (43%)." });
    else if (kind === 7 && index % 16 === 15) events.push({ ...base, sender: "human", text: `Approved: May I change file ${index - 2}?` });
    else if (kind === 7) events.push({ ...base, kind: "error", text: "Claude could not answer: the service did not respond" });
    else events.push({ ...base, text: body });
  }
  return events;
}

test("the cost on a large sample", { skip: process.env.CONSILIUM_MEASURE ? false : "a measurement, not a check: set CONSILIUM_MEASURE=1" }, () => {
  const middle = (times) => times.sort((left, right) => left - right)[Math.floor(times.length / 2)];
  const all = (scan, events) => {
    const started = performance.now();
    const answered = scan.answeredRequests(events);
    const waiting = scan.pendingRequests(events, answered, 0);
    scan.localAutoApprovalSignature(events, waiting, true);
    return performance.now() - started;
  };
  for (const count of [5_000, 20_000]) {
    const events = largeSample(count);
    const megabytes = events.reduce((sum, one) => sum + one.text.length, 0) / 1e6;
    const fast = kept();
    assert.deepEqual(answers(fast, events, chance(1)), answers(plain, events, chance(1)));
    // What the window does: one more event, a new list, all three scans.
    const arrival = (scan) => middle(Array.from({ length: 21 }, (_, round) =>
      all(scan, [...events, { ...events[5], id: `late-${count}-${round}`, seq: count + round + 1 }])));
    const before = arrival(plain);
    const after = arrival(fast);
    // Opening it: none of these messages has been seen, so each is read once.
    const opened = (scan) => middle(Array.from({ length: 9 }, () => all(scan, events.map((one) => ({ ...one })))));
    const openedBefore = opened(plain);
    const openedAfter = opened(fast);
    console.log(`${count} events, ${megabytes.toFixed(1)} MB of text: the three scans for one arriving event ` +
      `${before.toFixed(1)} ms before, ${after.toFixed(2)} ms after; for a conversation just opened ` +
      `${openedBefore.toFixed(1)} ms before, ${openedAfter.toFixed(1)} ms after`);
  }
});

for (const [label, scan] of [["cached", kept()], ["uncached", plain]]) {
  test(label + " rejects damaged local approval markers", () => {
    const ask = {
      id: "asked", seq: 1, ts: NOW, sender: "gpt",
      kind: "message", to: [], via: null,
      text: "REQUEST: continue?", requests: ["continue?"],
    };
    const header = "Auto-continue: auto-approved because Auto-run this chat is on:\nApproved: continue?";
    const proof = {
      id: "proof", seq: 2, ts: NOW, sender: "consilium",
      kind: "system", to: ["gpt"], via: null, text: header,
    };
    const marker = '\nAuto-approval request refs: [["asked",0]]';
    for (const suffix of [
      '\nAuto approval request refs: [["other",0]]',
      '\nAuto-approval request refs:[["other",0]]',
      '\nAuto-approval request refs: [["asked",0],["other","bad"]]',
      '\nAuto-approval request refs: [["asked",0],["",1]]',
      '\nAuto-approval request refs: [["asked",0],["   ",1]]',
      '\n  Auto-approval request refs: [["asked",0]]',
      marker + marker,
      marker + '\nAuto approval request refs: [["other",0]]',
    ]) {
      const invalid = { ...proof, text: header + suffix };
      assert.equal(scan.answeredRequests([ask, invalid]).size, 0, suffix);
      assert.equal(scan.answeredRequests([invalid, ask]).size, 0, suffix);
    }
    for (const invalid of [
      { to: [] }, { kind: "message" },
      { source_event: "ev:remote/1" }, { via: "remote" },
    ]) {
      assert.equal(scan.answeredRequests([ask, { ...proof, ...invalid }]).size, 0);
    }
    assert.equal(scan.answeredRequests([ask, proof]).get("asked:0"), "approved");
    const exact = { ...proof, text: header + marker };
    assert.equal(scan.answeredRequests([ask, exact]).get("asked:0"), "approved");
    assert.equal(scan.answeredRequests([exact, ask]).get("asked:0"), "approved");
  });

  test(label + " legacy approvals respect the addressed requester", () => {
    const requests = ["claude", "gpt"].map((sender, index) => ({
      id: "ask-" + sender,
      seq: index + 1,
      ts: NOW,
      sender,
      kind: "message",
      via: null,
      to: [],
      text: "REQUEST: continue?",
      requests: ["continue?"],
    }));

    for (const [to, expected] of [
      [["gpt"], { "ask-gpt:0": "approved" }],
      [["claude"], { "ask-claude:0": "approved" }],
      [["gemini"], {}],
      [[], {}],
    ]) {
      const receipt = {
        id: "receipt",
        seq: 3,
        ts: NOW,
        sender: "consilium",
        kind: "system",
        via: null,
        to,
        text: "Auto-continue: auto-approved:\nApproved: continue?\nGo ahead with what you asked.",
      };
      const actual = Object.fromEntries(
        scan.answeredRequests([...requests, receipt])
      );
      assert.deepEqual(actual, expected, "recipient " + JSON.stringify(to));
    }
  });
}





for (const [label, scan] of [["cached", kept()], ["uncached", plain]]) {
  test(label + " exact approvals survive reversed delivery", () => {
    const base = {
      ts: 9999900, via: null, to: [], kind: "message",
      sender: "gpt", requests: ["continue?"],
      text: "REQUEST: continue?",
    };
    const first = { ...base, id: "early-first", seq: 1 };
    const second = { ...base, id: "early-second", seq: 2 };
    const protectedAsk = {
      ...base, id: "early-manual", seq: 3,
      requests: ["[HUMAN_ONLY] Publish?"],
      text: "REQUEST: [HUMAN_ONLY] Publish?",
    };
    const receipt = (id, to = ["gpt"], index = 0) => ({
      id: "receipt-" + id, seq: 4, ts: 9999950,
      sender: "consilium", kind: "system", via: null, to,
      text: "Auto-continue: auto-approved:\nApproved: continue?\n" +
        "Auto-approval request refs: " + JSON.stringify([[id, index]]),
    });
    const check = (events, expected, reason) => {
      assert.deepEqual(
        Object.fromEntries(scan.answeredRequests(events)),
        expected, reason
      );
    };

    const exact = receipt(second.id);
    const expected = { "early-second:0": "approved" };
    check([first, second, exact], expected, "normal delivery");
    check([exact, first, second], expected, "receipt delivered first");
    check([exact, first, second, exact], expected, "duplicate receipt");
    check([receipt(second.id, ["claude"]), second], {}, "wrong recipient");
    check([receipt(second.id, ["gpt"], 1), second], {}, "wrong index");
    check([receipt(protectedAsk.id), protectedAsk], {}, "human only");
    check([exact, first], {}, "same wording with a different ID");
    check([{ ...exact, via: "Mac" }, second], {}, "untrusted linked note");
  });
}

test("exact local approvals survive reversed delivery without approving unrelated requests", () => {
  const scan = kept();

  function ask(id, sender, text, seq) {
    return {
      id, sender, seq, ts: NOW, via: null, to: [],
      kind: "message", text: "REQUEST: " + text, requests: [text],
    };
  }

  function receipt(id, to, index = 0) {
    return {
      id: "approval-" + id, seq: 10, ts: NOW,
      sender: "consilium", kind: "system", via: null, to,
      text: "Auto-continue: auto-approved:\nApproved: continue?\n" +
        "Auto-approval request refs: " + JSON.stringify([[id, index]]),
    };
  }

  const first = ask("first", "claude", "continue?", 1);
  const second = ask("second", "gpt", "continue?", 2);
  const protectedAsk = ask("manual", "gpt", "[HUMAN_ONLY] continue?", 3);
  const approval = receipt("second", ["gpt"]);
  const resolved = (events) => Object.fromEntries(scan.answeredRequests(events));

  assert.deepEqual(resolved([first, second, approval]), {
    "second:0": "approved",
  });
  assert.deepEqual(resolved([approval, first, second]), {
    "second:0": "approved",
  });
  assert.deepEqual(resolved([approval, approval, first, second]), {
    "second:0": "approved",
  });
  assert.deepEqual(resolved([receipt("second", ["claude"]), second]), {});
  assert.deepEqual(resolved([receipt("second", ["gpt"], 1), second]), {});
  assert.deepEqual(resolved([receipt("manual", ["gpt"]), protectedAsk]), {});
  assert.deepEqual(resolved([approval, first]), {});
  assert.deepEqual(resolved([approval, { ...second, via: "Mac" }]), {});
});
