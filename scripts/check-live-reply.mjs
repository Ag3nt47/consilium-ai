// Read-only cross-check for a single plain-text turn in a disposable desktop
// profile. The observer must read the two prefixes in the actual window.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const digest = text => createHash("sha256").update(text).digest("hex");

export function checkLiveReply(journal, duringHash, answerHash, first, second) {
  if (!journal.endsWith("\n")) throw new Error("Expected a finished journal line.");
  const lines = journal.slice(0, -1).split("\n");
  const rows = lines.map(line => {
    try { return JSON.parse(line); }
    catch { throw new Error("Invalid journal record."); }
  });
  const [ask, seen, reply] = rows.slice(-3);
  if (!ask?.id || !ask.conversation || ask.sender !== "human" || ask.kind !== "message"
      || !Array.isArray(ask.to) || ask.to.length !== 1 || ask.to[0] !== "qwen"
      || seen?.sender !== "qwen" || seen.kind !== "seen" || seen.text !== ""
      || !Array.isArray(seen.seen) || seen.seen.length !== 1 || seen.seen[0] !== ask.id
      || reply?.sender !== "qwen" || reply.kind !== "message" || reply.trigger !== ask.id
      || !rows.every((row, i) => row?.conversation === ask.conversation && row.seq === i + 1)
      || rows.slice(0, -3).some(row => row.sender !== "consilium" || row.kind !== "system")) {
    throw new Error("Expected one fresh Qwen turn with its read receipt and a single linked answer.");
  }
  if (digest(lines.slice(0, -1).join("\n") + "\n") !== duringHash) {
    throw new Error("Saved history changed between the draft and the final append.");
  }
  if (digest(reply.text) !== answerHash) throw new Error("Saved text differs from the model output.");
  if (!first?.trim() || !second?.startsWith(first) || second.length <= first.length
      || !reply.text.startsWith(second) || second.length >= reply.text.length) {
    throw new Error("Expected two growing, unfinished prefixes of the saved answer.");
  }
  return { question: ask.seq, receipt: seen.seq, answer: reply.seq, characters: [...reply.text].length };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [file, during, answer, first, second] = process.argv.slice(2);
  if (process.argv.length !== 7) throw new Error("Supply the trial JSONL, its in-flight SHA-256, the model SHA-256 and two visible prefixes.");
  console.log(checkLiveReply(readFileSync(file, "utf8"), during, answer, first, second));
}
