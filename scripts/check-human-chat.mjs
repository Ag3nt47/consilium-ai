#!/usr/bin/env node

import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { defaultDataDir } from "./peer-sync-doctor.mjs";

const conversationId = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;
const generated = /^(?:Ran command from |Denied command from |Approved:|Denied:)/;

function optionalJson(file, fallback) {
  try {
    return JSON.parse(readFileSync(file, "utf8"));
  } catch (error) {
    if (error.code === "ENOENT") return fallback;
    throw new Error(`Cannot read ${file}`, { cause: error });
  }
}

function readJournal(file) {
  const lines = readFileSync(file, "utf8").split("\n");
  // The store appends a newline with each event. A reader can catch an in-progress last write.
  lines.pop();
  return lines.flatMap((line, index) => {
    if (!line.trim()) return [];
    try {
      const event = JSON.parse(line);
      if (!event?.id || !Number.isSafeInteger(event.seq) || typeof event.text !== "string"
        || !event.sender || !event.kind || (event.seen !== undefined && !Array.isArray(event.seen))) {
        throw new Error("Invalid event");
      }
      return [event];
    } catch (error) {
      throw new Error(`Invalid journal record in ${file} at line ${index + 1}`, { cause: error });
    }
  });
}

function isHumanChat(event) {
  return event.kind === "message" && event.sender === "human"
    && (event.text.trim() || event.attachments?.length)
    && !generated.test(event.text.trimStart());
}

export function checkHumanChat({ dataDir = process.env.CONSILIUM_DATA || defaultDataDir(), conversation, after = 0,
  since = 0, showText = false } = {}) {
  if (conversation && !conversationId.test(conversation)) throw new Error("Invalid conversation ID");
  const dir = join(dataDir, "conversations");
  const files = readdirSync(dir);
  const ids = conversation ? [conversation] : files
    .filter(file => file.endsWith(".jsonl") && conversationId.test(file.slice(0, -6)))
    .map(file => file.slice(0, -6)).sort();
  const shared = optionalJson(join(dir, "network.tasks.json"), null);
  const open = [];
  let checked = 0;
  for (const id of ids) {
    if (!files.includes(`${id}.jsonl`)) {
      if (files.includes(`${id}.json`)) continue;
      throw new Error(`Conversation ${id} was not found`);
    }
    const deleted = new Set(optionalJson(join(dir, `${id}.retracted.json`), []));
    const board = shared ?? optionalJson(join(dir, `${id}.tasks.json`), { tasks: [] });
    const taskIds = new Set((board.board ?? board).tasks.map(task => task.id));
    const events = readJournal(join(dir, `${id}.jsonl`)).filter(event => !deleted.has(event.id));
    const pending = new Map();
    for (const event of events) {
      if (isHumanChat(event) && event.seq > after && event.ts >= since) {
        checked++;
        pending.set(event.id, {
          conversation: id, seq: event.seq, id: event.id, via: event.via ?? "chat", status: "unanswered",
          ...(showText ? { text: event.text || "(attachment)" } : {}),
        });
        continue;
      }
      if (event.sender === "human" || !event.seen?.length) continue;
      const reply = event.kind === "message" && event.sender !== "consilium" && event.text.trim();
      const task = event.kind === "system" && event.sender === "consilium"
        && event.text.startsWith("Tasks:")
        && [...event.text.matchAll(/\b(?:added|took|reopened|handed|finished|is blocked on) #(\d+)\b/g)]
          .some(match => taskIds.has(Number(match[1])));
      for (const about of event.seen) {
        const chat = pending.get(about);
        if (!chat || chat.seq >= event.seq) continue;
        if (reply || task) pending.delete(about);
        else if (event.kind === "seen" && chat.status === "unanswered") chat.status = "seen";
        else if (event.kind === "error") chat.status = "reply failed";
      }
    }
    open.push(...pending.values());
  }
  return { checked, covered: checked - open.length, open };
}

function main() {
  const { values } = parseArgs({ options: {
    "data-dir": { type: "string" },
    conversation: { type: "string" },
    after: { type: "string" },
    since: { type: "string" },
    watch: { type: "boolean" },
    interval: { type: "string", default: "15" },
    "show-text": { type: "boolean" },
    json: { type: "boolean" },
    help: { type: "boolean", short: "h" },
  } });
  if (values.help) {
    console.log("Usage: npm run chat:check -- [--conversation UUID] [--after SEQ] [--since ISO-DATE]");
    console.log("       [--data-dir PATH] [--show-text] [--json] [--watch] [--interval SECONDS]");
    return;
  }
  const after = Number(values.after ?? 0);
  const since = values.since ? Date.parse(values.since) : 0;
  const interval = Number(values.interval);
  if (!Number.isSafeInteger(after) || after < 0 || (after && !values.conversation)) {
    throw new Error("--after requires a nonnegative sequence and --conversation");
  }
  if (!Number.isFinite(since)) throw new Error("--since requires an ISO date or timestamp");
  if (!Number.isInteger(interval) || interval < 1 || interval > 86400) {
    throw new Error("--interval must be 1 to 86400 seconds");
  }
  let last = "";
  const scan = () => {
    const report = checkHumanChat({ dataDir: values["data-dir"], conversation: values.conversation,
      after, since, showText: values["show-text"] });
    const signature = JSON.stringify(report);
    if (last !== signature) {
      if (values.json) console.log(signature);
      else {
        console.log(`${report.covered}/${report.checked} human chats have a linked reply or task. ${report.open.length} need review.`);
        for (const chat of report.open) {
          console.log(`  ${chat.conversation} #${chat.seq} ${chat.via} · ${chat.status}`);
          if (chat.text) console.log(JSON.stringify(chat.text));
        }
      }
      last = signature;
    }
    return report.open.length ? 1 : 0;
  };
  if (!values.watch) {
    process.exitCode = scan();
    return;
  }
  const tick = () => {
    try {
      scan();
    } catch (error) {
      const status = `Human chat check failed: ${error.message}`;
      if (status !== last) console.error(status);
      last = status;
    }
  };
  tick();
  setInterval(tick, interval * 1000);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main();
  } catch (error) {
    console.error(error.message);
    process.exitCode = 2;
  }
}
