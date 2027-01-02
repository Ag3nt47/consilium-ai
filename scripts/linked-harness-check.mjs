#!/usr/bin/env node
// Offline, read-only check of a dedicated #771 trial. No app, link configuration,
// project, attachment, or provider access. Never print an exception or saved value.
import { createHash } from "node:crypto";
import { closeSync, constants, fstatSync, lstatSync, openSync, readSync, realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const UUID = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/;
const SOURCE = "LH771-OWNER";
const RUN = "LH771-RUN-";
const usage = "Use owner PROFILE OWNER_ID or linked PROFILE MIRROR_ID RUN_ID CODE chat|project [--require-reply]. See docs/LINKED_HARNESS_TRIAL.md.";

class TrialError extends Error {}
function requireTrial(ok, reason) {
  if (!ok) throw new TrialError(reason);
}

function readText(folder, name, limit) {
  const file = join(folder, name);
  const before = lstatSync(file, { bigint: true });
  const valid = (stat) => stat.isFile() && stat.nlink === 1n && stat.size > 0 && stat.size <= limit
    && before.dev === stat.dev && before.ino === stat.ino && before.size === stat.size && before.mtimeNs === stat.mtimeNs;
  requireTrial(valid(before) && realpathSync(file) === file, "Expected a small, direct, regular trial file.");
  const fd = openSync(file, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0) | (constants.O_NONBLOCK ?? 0));
  try {
    const stable = () => valid(fstatSync(fd, { bigint: true })) && valid(lstatSync(file, { bigint: true }));
    const changed = "Trial data changed. Wait for sync to settle and retry.";
    requireTrial(stable(), changed);
    const bytes = Buffer.alloc(Number(before.size));
    for (let offset = 0; offset < bytes.length;) {
      const count = readSync(fd, bytes, offset, bytes.length - offset, null);
      requireTrial(count > 0, changed);
      offset += count;
    }
    requireTrial(stable(), changed);
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } finally {
    closeSync(fd);
  }
}

function chat(folder, id) {
  const meta = JSON.parse(readText(folder, id + ".json", 64 * 1024));
  const log = readText(folder, id + ".jsonl", 1024 * 1024);
  const invalid = "Expected a complete, unmodified trial conversation.";
  requireTrial(meta.id === id && Number.isSafeInteger(meta.created) && meta.created > 0 && log.endsWith("\n"), invalid);
  const lines = log.slice(0, -1).split("\n");
  requireTrial(lines.length <= 256, invalid);
  const events = lines.map((line) => JSON.parse(line));
  requireTrial(events.every((event, index) => event.conversation === id && event.seq === index + 1
    && typeof event.id === "string" && UUID.test(event.id) && typeof event.text === "string"
    && typeof event.sender === "string" && typeof event.kind === "string"), invalid);
  requireTrial(new Set(events.map(event => event.id)).size === events.length, invalid);
  // Check decoded fields too. For example, a saved attachment name or a chat
  // title might disclose the draft even when no message body contains it.
  const saved = JSON.stringify([meta, events]);
  requireTrial(!saved.includes("LH771-DRAFT"), "The unsent draft marker appeared in the saved chat.");
  const humans = events.filter((event) => event.sender === "human");
  requireTrial(humans.length === 1, "Use a fresh trial chat with just one human message.");
  return { meta, events, human: humans[0], saved };
}

// The code identifies a test event without disclosing the saved UUID. It is
// neither a secret nor an authentication mechanism.
function sourceCode({ meta, human, events, saved }, linked) {
  requireTrial((linked ? Number.isSafeInteger(meta.mirrored_at) && meta.mirrored_at > 0 : meta.mirrored_at == null)
    && human.text.includes(SOURCE) && (human.kind === "message" || (linked && human.kind === "history")),
  "Choose the trial source chat on the correct computer.");
  requireTrial(!saved.includes(RUN) && events.every((e) => !e.harness), "The source contains harness activity or a run marker.");
  const origin = /^ev:[a-zA-Z0-9_.-]{1,64}\/(.+)$/.exec(human.source_event ?? "")?.[1];
  requireTrial(linked ? !!origin && UUID.test(origin) : human.source_event == null && human.via == null,
    "Expected the original human message or its linked copy.");
  return RUN + createHash("sha256").update("consilium/771/" + (linked ? origin : human.id)).digest("hex").slice(0, 20);
}

function checkReply(events, human, workspace) {
  // An ordinary harness run can also have the same request and reply.
  // Match engine.rs::harness_scope for this chat-only linked launch.
  const launch = JSON.stringify(["local-harness-v1", human.conversation, human.to[0], workspace ?? null, "chat"]);
  requireTrial(human.harness_scope === createHash("sha256").update(launch).digest("hex"),
    "Expected a saved local launch matching this chat, pilot, folder and Chat access.");

  // A valid request alone does not show that its chosen pilot answered.
  // Restrict this stronger check to the simple, one-response trial.
  const earlier = new Set();
  for (const event of events) {
    requireTrial(event.via == null && event.source_event == null && event.signal_group == null
      && (event.trigger == null || earlier.has(event.trigger))
      && (event.seen === undefined || (Array.isArray(event.seen) && event.seen.every(id => earlier.has(id)))),
    "Expected local activity referring only to earlier events in the new chat.");
    earlier.add(event.id);
  }
  const replies = events.filter(event => event !== human && event.kind === "message");
  const reply = replies[0];
  requireTrial(replies.length === 1 && reply.sender === human.to[0] && reply.trigger === human.id && reply.text.trim(),
    "Expected exactly one reply from the selected pilot to the harness request.");
}

function verify(args) {
  const [role, profile, sourceId, runId, code, mode] = args;
  const linked = role === "linked";
  const requireReply = args.length === 7 && args[6] === "--require-reply";
  requireTrial(profile && UUID.test(sourceId) && (linked
    ? (args.length === 6 || requireReply) && UUID.test(runId) && runId !== sourceId && ["project", "chat"].includes(mode)
    : role === "owner" && args.length === 3), usage);
  const folder = join(realpathSync(resolve(profile)), "conversations");
  requireTrial(lstatSync(folder).isDirectory() && realpathSync(folder) === folder, "Use the direct conversations folder.");
  const source = chat(folder, sourceId);
  const expected = sourceCode(source, linked);
  if (!linked) return "Owner journal matches. Trial code " + expected;
  requireTrial(code === expected, "The linked source does not match the owner trial code.");
  const { meta, events, human, saved } = chat(folder, runId);
  requireTrial(meta.mirrored_at == null && meta.created >= source.meta.mirrored_at
    && (mode === "chat" ? meta.workspace == null : typeof meta.workspace === "string" && !!meta.workspace.trim()),
  "Expected a separate local chat with the chosen destination mode.");
  requireTrial(events[0] === human && human.kind === "message" && human.harness === true
    && human.via == null && human.source_event == null && human.trigger == null && human.signal_group == null
    && Array.isArray(human.to) && human.to.length === 1 && typeof human.to[0] === "string" && !!human.to[0].trim()
    && human.text.startsWith("@" + human.to[0] + " ") && human.text.split(RUN).length === 2
    && human.text.match(/\bLH771-RUN-[\w-]+/g)?.[0] === code
    && [human.seen, human.attachments].every((a) => a === undefined || (Array.isArray(a) && !a.length))
    && !saved.includes(SOURCE) && events.every((e) => e === human || !e.harness),
  "Expected one fresh local harness request, one pilot and no source marker, references or attachments.");
  if (requireReply) {
    checkReply(events, human, meta.workspace);
    return "Linked journals and pilot reply match. Recheck the owner journal and complete the manual observations.";
  }
  return "Linked journals match. Recheck the owner journal and complete the manual observations.";
}

// Limit errors to fixed messages. Even JSON parse and filesystem failures may
// include a private excerpt or path in the original exception.
export function checkTrial(args) {
  try {
    return { ok: true, message: verify(args) };
  } catch (error) {
    return { ok: false, message: error instanceof TrialError ? error.message : "Trial data is missing, unreadable or malformed." };
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const result = checkTrial(process.argv.slice(2));
  console.log(result.message);
  process.exitCode = result.ok ? 0 : 1;
}
