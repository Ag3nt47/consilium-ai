import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { stripTypeScriptTypes } from "node:module";

const path = new URL("../src/App.tsx", import.meta.url);
const app = readFileSync(path, "utf8").replace(/\r\n/g, "\n");
const functions = [
  "requestKey", "requestResponseTargets", "requestWords", "withdraws", "requiresHumanApproval", "requestText",
  "localAutoApprovalSignature", "answeredRequests", "pendingRequests",
];
const source = functions.map((name) => {
  const declaration = app.match(new RegExp("^function " + name + "\\([\\s\\S]*?^}$", "m"));
  assert.ok(declaration, "Missing " + name + " in App.tsx");
  return declaration[0];
}).join("\n");

const outputText = stripTypeScriptTypes(source);
const STALE_AFTER_MS = 60_000;
const now = 120_000;
const { requestResponseTargets, localAutoApprovalSignature, answeredRequests, pendingRequests } = runInNewContext(
  `${outputText}\n({ requestResponseTargets, localAutoApprovalSignature, answeredRequests, pendingRequests });`,
  { STALE_AFTER_MS, Date: { now: () => now } },
);

function reply(id, seq, text, ts = now) {
  return { id, seq, text, ts, sender: "claude", kind: "message", to: [], via: null };
}

function receipt(seq, eventId, index) {
  return {
    id: `receipt-${seq}`, seq, ts: now, sender: "consilium", kind: "system",
    to: ["claude"], via: null,
    text: [
      "Auto-continue: auto-approved:",
      "Approved: continue?",
      `Auto-approval request refs: ${JSON.stringify([[eventId, index]])}`,
    ].join("\n"),
  };
}

test("a linked request response keeps its remote provenance even when a local AI has the same id", () => {
  const remote = { ...reply("remote-request", 2, "REQUEST: Continue?"), via: "Other PC" };
  const local = reply("local-request", 3, "REQUEST: Continue?");
  const selected = { to: [], useLocalFallback: false };
  const route = (key) => requestResponseTargets([remote, local], key, "claude", ["claude"], selected);
  const remoteRoute = route("remote-request:0");
  assert.deepEqual(Array.from(remoteRoute.to), []);
  assert.equal(remoteRoute.useLocalFallback, true, "the backend verifies the enrolled peer for this exact request");
  const localRoute = route("local-request:0");
  assert.deepEqual(Array.from(localRoute.to), ["claude"]);
  assert.equal(localRoute.useLocalFallback, false);
  assert.match(app, /api\.send\(current, decisionText\(request, approved\), to, composerRounds\(\), false, \[\], useLocalFallback, key\)/);
  assert.match(app, /api\.send\(current, responseText\(request, response\), to, composerRounds\(\), false, \[\], useLocalFallback, key\)/);
});

test("a receipt approves the fresh request when an expired request has the same wording", () => {
  const events = [
    reply("expired", 1, "REQUEST: continue?", 0),
    { ...reply("human", 2, "go"), sender: "human" },
    reply("fresh", 3, "REQUEST: continue?"),
  ];
  assert.deepEqual(Array.from(pendingRequests(events, answeredRequests(events), 2)), ["fresh:0"]);

  events.push(receipt(4, "fresh", 0));
  const answered = answeredRequests(events);
  assert.equal(answered.has("expired:0"), false);
  assert.equal(answered.get("fresh:0"), "approved");
  assert.deepEqual(Array.from(pendingRequests(events, answered, 2)), []);
});

test("a receipt for the withdrawn index leaves the repeated request pending", () => {
  const events = [
    reply("repeated", 2, "REQUEST: continue?\nWITHDRAW: continue?\nREQUEST: continue?"),
    receipt(3, "repeated", 0),
  ];
  const pending = answeredRequests(events);
  assert.equal(pending.get("repeated:0"), "withdrawn");
  assert.deepEqual(Array.from(pendingRequests(events, pending, 1)), ["repeated:2"]);

  events.push(receipt(4, "repeated", 1));
  const answered = answeredRequests(events);
  assert.equal(answered.get("repeated:0"), "withdrawn");
  assert.equal(answered.get("repeated:2"), "approved");
  assert.deepEqual(Array.from(pendingRequests(events, answered, 1)), []);
});

test("a receipt selects the second request in a CRLF reply", () => {
  const events = [reply("windows", 2, "REQUEST: first?\r\nREQUEST: continue?\r\n")];
  assert.deepEqual(
    Array.from(pendingRequests(events, answeredRequests(events), 1)),
    ["windows:0", "windows:1"],
  );

  events.push(receipt(3, "windows", 1));
  const answered = answeredRequests(events);
  assert.equal(answered.has("windows:0"), false);
  assert.equal(answered.get("windows:1"), "approved");
  assert.deepEqual(Array.from(pendingRequests(events, answered, 1)), ["windows:0"]);
});

test("auto-run cannot resolve a human-only request but a direct human answer can", () => {
  const request = "[HUMAN_ONLY] Publish without the Security Center?";
  const events = [
    reply("release", 1, `REQUEST: ${request}`),
    { ...reply("human-status", 2, "continue"), sender: "human" },
    receipt(3, "release", 0),
  ];

  let answered = answeredRequests(events);
  assert.equal(answered.has("release:0"), false);
  assert.deepEqual(
    Array.from(pendingRequests(events, answered, 2)),
    ["release:0"],
    "a fresh human-only request before the latest human message stays in the tray",
  );

  events.push({ ...reply("human-denial", 4, `Denied: ${request}`), sender: "human" });
  answered = answeredRequests(events);
  assert.equal(answered.get("release:0"), "denied");
  assert.deepEqual(Array.from(pendingRequests(events, answered, 2)), []);
});

test("replacing one pending request with another changes the Auto-run wake key", () => {
  const requestA = reply("request-a", 2, "REQUEST: approve A?");
  const requestB = reply("request-b", 4, "REQUEST: approve B?");
  const first = localAutoApprovalSignature([requestA], ["request-a:0"], true);
  const second = localAutoApprovalSignature(
    [requestA, receipt(3, "request-a", 0), requestB],
    ["request-b:0"],
    true,
  );

  assert.equal(first, "request-a:0");
  assert.equal(second, "request-b:0");
  assert.notEqual(second, first, "request B must trigger a fresh effect after request A resolves");
});

test("the Auto-run wake key ignores human, mirrored, switched-off and human-only requests", () => {
  const ordinary = reply("ordinary", 2, "REQUEST: approve A?");
  const mirrored = { ...reply("mirrored", 3, "REQUEST: approve B?"), via: "peer" };
  const offline = { ...reply("offline", 4, "REQUEST: approve C?"), sender: "gemini" };
  const pending = ["ordinary:0", "mirrored:0", "offline:0"];

  assert.equal(localAutoApprovalSignature([ordinary, mirrored, offline], pending, true, ["gemini"]), "ordinary:0");
  assert.equal(localAutoApprovalSignature([ordinary], ["ordinary:0"], false), "", "Auto-run off never wakes");
  assert.equal(localAutoApprovalSignature([ordinary], [], true), "", "answered requests never wake");
});
