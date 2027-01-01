// Read-only check for the synthetic three-turn trial in docs/SHAPED_REPLY_TRIAL.md.
// Never print prompt text, journal records or local paths.
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const questions = [
  "What is 4 plus 7? Only answer with the number. No command or task changes.",
  "Please confirm that the retry worked.",
  "Please confirm the next reply is plain."
];
const replies = ["11", "The retry worked.", "The next reply is plain."];
const omitted = "Consilium left out a command from Qwen because you asked for an answer without commands.";

function records(source) {
  if (!source.endsWith("\n")) throw new Error("Incomplete trial file.");
  try { return source.slice(0, -1).split("\n").map(line => JSON.parse(line)); }
  catch { throw new Error("Invalid trial JSONL."); }
}

export function checkInstalledShapes(journal, trace) {
  const requests = records(trace);
  if (requests.length !== 4 || requests.some((r, i) =>
    r?.n !== i + 1 || r.model !== "qwen2.5-coder-0.5b-instruct" || r.stream !== false ||
    (i < 2 ? r.shape !== "json_schema" || r.strict !== true ||
      JSON.stringify(r.required) !== '["answer","beyond","command","tasks"]' : r.shape !== null))) {
    throw new Error("Expected two strict schema requests followed by two plain requests.");
  }

  const rows = records(journal);
  const chat = rows[0]?.conversation;
  if (!chat || rows.some((r, i) => r?.conversation !== chat || r.seq !== i + 1 || !r.id)
      || new Set(rows.map(r => r.id)).size !== rows.length) throw new Error("Invalid event sequence.");
  let at = 0;
  const answers = [];
  for (let i = 0; i < questions.length; i++) {
    // Startup and rule-book checks can precede the first question or a restart.
    if (i < 2) {
      while (rows[at]?.sender === "consilium" && rows[at].kind === "system" && rows[at].text !== omitted) at++;
    }
    const ask = rows[at++], seen = rows[at++];
    if (ask?.sender !== "human" || ask.kind !== "message" || ask.text !== questions[i]
        || !Array.isArray(ask.to) || ask.to.length !== 1 || ask.to[0] !== "qwen"
        || seen?.sender !== "qwen" || seen.kind !== "seen" || !Array.isArray(seen.seen) || seen.seen.length !== 1 || seen.seen[0] !== ask.id) {
      throw new Error("Question or read receipt does not match.");
    }
    if (i === 0) {
      const notice = rows[at++];
      if (notice?.sender !== "consilium" || notice.kind !== "system" || notice.text !== omitted) {
        throw new Error("Missing command omission notice.");
      }
    }
    const reply = rows[at++];
    if (reply?.sender !== "qwen" || reply.kind !== "message" || reply.trigger !== ask.id || reply.text !== replies[i]) {
      throw new Error("Unexpected reply or trigger.");
    }
    answers.push(reply.seq);
  }
  if (at !== rows.length) throw new Error("Unexpected trailing events.");
  return { requests: requests.length, answers };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv.length !== 4) throw new Error("Supply a disposable chat journal and the provider trace.");
  console.log(checkInstalledShapes(readFileSync(process.argv[2], "utf8"), readFileSync(process.argv[3], "utf8")));
}
