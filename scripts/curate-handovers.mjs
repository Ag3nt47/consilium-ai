#!/usr/bin/env node
// Turns Consilium's hand-over log into training pairs for a local model, for you to review
// before any training. It runs outside the app and changes nothing in it.
//
// Usage: node scripts/curate-handovers.mjs LOG.jsonl OUT_DIR [--dry-run]
//   LOG.jsonl  logs/handovers.jsonl from Consilium's data folder (Settings turns the log on)
//   OUT_DIR    a folder outside any Git project; it receives sft.jsonl, dpo.jsonl, eval.jsonl
//              and report.json
//   --dry-run  prints the report and writes nothing
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// What must never reach a training file. The app masks these when it writes the log; a pair
// that still holds one is dropped whole, not patched.
const SECRETS = [
  /AKIA[0-9A-Z]{16}/,
  /gh[pousr]_[A-Za-z0-9]{30,}/,
  /github_pat_[A-Za-z0-9_]{30,}/,
  /(^|[^A-Za-z0-9_-])sk-(proj-|ant-|live-)?[A-Za-z0-9_]{20,}/,
  /xox[abprs]-[A-Za-z0-9-]{10,}/,
  /-{5}BEGIN [A-Z ]*PRIVATE KEY-{5}/,
  /(password|passwd|secret|api[_-]?key|token)\s*[:=]\s*["']?[^\s"'[<$]{8,}/i,
];
const EMAIL = /\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b/g;
// A person's own folder says who they are: /Users/name, /home/name, C:\Users\name.
const HOME_FOLDERS = [/\/(Users|home)\/[^/\s"'`]+/g, /[A-Za-z]:\\Users\\[^\\\s"'`]+/g];

/** Text with what identifies a person taken out: email addresses and home folders. */
export function withoutPersonalDetails(text) {
  let out = String(text ?? "").replace(EMAIL, "<email>");
  for (const folder of HOME_FOLDERS) out = out.replace(folder, "~");
  return out;
}

export function holdsSecret(text) {
  return SECRETS.some((secret) => secret.test(text));
}

/** An attempt that is the same command again and again teaches nothing. */
function noisy(request, attempt) {
  const commands = [...attempt.matchAll(/```[a-z]*\n([\s\S]*?)```/g)].map((match) => match[1].trim());
  const most = Math.max(0, ...commands.map((command) => commands.filter((other) => other === command).length));
  const said = attempt.split("\n").filter((line) => !/^\s*(BEYOND:|\[Consilium)/.test(line)).join("\n").trim();
  return most >= 3 || said === request.trim();
}

const digest = (text) => crypto.createHash("sha256").update(text).digest();

/**
 * Pairs each hand-over with its resolution and keeps the pairs worth learning from.
 * `lines` are the lines of the log. Returns the training rows, the held-out rows and a report.
 */
export function curate(lines) {
  const report = { read: 0, malformed: 0, handovers: 0, pairs: 0, held_out: 0, dropped: {}, models: {} };
  const drop = (why) => {
    report.dropped[why] = (report.dropped[why] ?? 0) + 1;
  };
  const handovers = [];
  const resolutions = new Map();
  for (const line of lines) {
    if (!line.trim()) continue;
    report.read += 1;
    let entry;
    try {
      entry = JSON.parse(line);
    } catch {
      report.malformed += 1;
      continue;
    }
    if (entry?.kind === "handover" && typeof entry.id === "string") handovers.push(entry);
    else if (entry?.kind === "resolution" && typeof entry.handover === "string") {
      if (!resolutions.has(entry.handover)) resolutions.set(entry.handover, entry);
    } else report.malformed += 1;
  }
  report.handovers = handovers.length;
  const seen = new Set();
  const out = { sft: [], dpo: [], heldOut: [], report };
  for (const handover of handovers) {
    const resolution = resolutions.get(handover.id);
    if (!resolution) {
      drop("unresolved");
      continue;
    }
    const request = withoutPersonalDetails(handover.request).trim();
    const attempt = withoutPersonalDetails(handover.attempt).trim();
    const reply = withoutPersonalDetails(resolution.reply).trim();
    if (request.length < 10 || attempt.length < 20 || reply.length < 40) {
      drop("too_short");
      continue;
    }
    if ([request, attempt, reply].some(holdsSecret)) {
      drop("secret");
      continue;
    }
    if (noisy(request, attempt)) {
      drop("noisy");
      continue;
    }
    const key = digest(`${request}\n${attempt}`).toString("hex");
    if (seen.has(key)) {
      drop("duplicate");
      continue;
    }
    seen.add(key);
    const model = String(handover.model || "unknown");
    report.models[model] = (report.models[model] ?? 0) + 1;
    // Held out by the request, so the same request is never both trained on and tested with.
    if (digest(request)[0] % 10 === 0) {
      out.heldOut.push({ prompt: request, reference: reply, model });
      report.held_out += 1;
      continue;
    }
    out.sft.push({ messages: [{ role: "user", content: request }, { role: "assistant", content: reply }] });
    out.dpo.push({ prompt: request, chosen: reply, rejected: attempt });
    report.pairs += 1;
  }
  return out;
}

function insideGitProject(folder) {
  for (let at = path.resolve(folder); ; at = path.dirname(at)) {
    if (fs.existsSync(path.join(at, ".git"))) return true;
    if (at === path.dirname(at)) return false;
  }
}

function main(argv) {
  const dryRun = argv.includes("--dry-run");
  const [log, outDir] = argv.filter((arg) => !arg.startsWith("--"));
  if (!log || (!outDir && !dryRun)) {
    console.error("Usage: node scripts/curate-handovers.mjs LOG.jsonl OUT_DIR [--dry-run]");
    return 2;
  }
  if (!fs.existsSync(log)) {
    console.error(`There is no log at ${log}. Turn on "Keep a log of hand-overs for fine-tuning" in Consilium's settings first.`);
    return 2;
  }
  const result = curate(fs.readFileSync(log, "utf8").split("\n"));
  console.log(JSON.stringify(result.report, null, 2));
  if (dryRun) {
    console.log("Dry run: nothing was written.");
    return 0;
  }
  if (insideGitProject(outDir)) {
    console.error(`${outDir} is inside a Git project. Training data holds conversation text and must not be committed: choose a folder outside it.`);
    return 2;
  }
  fs.mkdirSync(outDir, { recursive: true });
  const write = (name, rows) => fs.writeFileSync(path.join(outDir, name), rows.map((row) => JSON.stringify(row)).join("\n") + (rows.length ? "\n" : ""));
  write("sft.jsonl", result.sft);
  write("dpo.jsonl", result.dpo);
  write("eval.jsonl", result.heldOut);
  fs.writeFileSync(path.join(outDir, "report.json"), JSON.stringify(result.report, null, 2) + "\n");
  console.log(`Wrote ${result.report.pairs} training pair(s) and ${result.report.held_out} held-out row(s) to ${outDir}. Read them before you train on them.`);
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
