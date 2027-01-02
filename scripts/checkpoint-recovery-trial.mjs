// Read-only checks for the disposable two-step worker and night-shift trials.
// Never print a prompt, a saved job, a path or a model response on failure.
import { isDeepStrictEqual as same } from "node:util";
import { pathToFileURL } from "node:url";

const present = value => typeof value === "string" && value.trim().length > 0;
const positive = value => Number.isSafeInteger(value) && value > 0;
const unchanged = (before, after, fields) =>
  fields.every(key => present(before[key]) && before[key] === after[key]);

export function workerRecovered({ before, after, requests, replies }) {
  if (!unchanged(before, after, ["id", "conversation", "folder", "agent", "session"]) ||
      before.status !== "running" || after.status !== "done" ||
      before.after_restart !== true || after.after_restart !== true ||
      before.access !== "read" || after.access !== "read" ||
      before.steps.length !== 2 || after.steps.length !== 2 ||
      requests.length !== 3 || !requests.every(Array.isArray) ||
      replies.length !== 3 || !replies.every(present)) return false;
  const [first, interrupted] = before.steps;
  const last = after.steps[1];
  if (!present(first.text) || !present(last.text) || first.text === last.text ||
      !same(first, after.steps[0]) || first.result !== replies[0].trim() ||
      first.tries.length !== 1 || first.tries[0].end !== "done" || first.tries[0].warm !== false ||
      interrupted.result !== null || interrupted.text !== last.text || last.result !== replies[2].trim() ||
      interrupted.tries.length !== 1 || last.tries.length !== 2) return false;
  const [pending] = interrupted.tries;
  const [cut, resumed] = last.tries;
  if (![first.tries[0].at, pending.at, resumed.at].every(positive) ||
      pending.at < first.tries[0].at || resumed.at <= cut.at ||
      pending.end !== "working" || pending.warm !== true || !same(cut, { ...pending, end: "cut_off" }) ||
      resumed.end !== "done" || resumed.warm !== true) return false;
  // Inspect the new instruction in each request. Older instructions in a resumed
  // provider's history are expected and do not mean a step was run again.
  const issued = requests.map(messages => messages.at(-1));
  return issued.every(({ role, content }, i) => role === "user" &&
    content.endsWith(`STEP ${i ? 2 : 1} OF 2, DO THIS NOW:\n${i ? last.text : first.text}`)) &&
    issued[2].content.includes("An earlier try at this step was cut off.") &&
    requests[2].some(m => m.role === "assistant" && m.content.trim() === first.result);
}

export function nightRecovered({ before, after, checkpoint, afterCheckpoint, prompt, events, answer }) {
  if (!unchanged(before, after, ["id", "conversation", "mission", "project", "copy", "base"]) ||
      before.state !== "working" || after.state !== "working" || before.tries !== 0 || after.tries !== 0 ||
      before.id !== checkpoint.job || before.copy === before.project ||
      !unchanged(before, checkpoint, ["project", "copy", "base"]) ||
      !same(checkpoint, afterCheckpoint) || !present(prompt) || !present(answer)) return false;
  const { base, commit, requirements, steps, uncommitted, changed, next } = checkpoint;
  if (![base, commit].every(hash => /^[a-f0-9]{40}$/.test(hash)) || base === commit ||
      !same(requirements, before.done_when) || requirements.length !== 1 || !present(requirements[0]) ||
      !same(steps, ["Save cobalt draft"]) || !same(uncommitted, ["second.txt"]) ||
      !same(changed, ["first.txt", "second.txt"]) || !next.includes("git diff HEAD")) return false;

  // A healthy endpoint or a saved checkpoint alone cannot show delivery.
  const note = events.findLast(e => e.sender === "consilium" && e.kind === "system" &&
    e.text.startsWith("The night shift goes on with this job.") && same(e.to, ["qwen"]));
  if (!note || !present(note.id) || !positive(note.seq) || note.conversation !== before.conversation) return false;
  const start = note.text.indexOf("WHERE IT STANDS");
  if (start < 0) return false;
  const block = note.text.slice(start);
  const required = [
    `Started from commit ${base.slice(0, 10)}; now at ${commit.slice(0, 10)}.`,
    "Required:\n- " + requirements[0], "Committed so far:\n- " + steps[0],
    "Changed, not committed:\n- " + uncommitted[0], "Next: " + next,
  ];
  const replies = events.filter(e => e.kind === "message" && e.sender === "qwen" &&
    e.conversation === before.conversation && e.trigger === note.id);
  const offset = prompt.indexOf(block);
  return required.every(line => block.includes(line)) && offset >= 0 && offset === prompt.lastIndexOf(block) &&
    replies.length === 1 && positive(replies[0].seq) && replies[0].seq > note.seq && replies[0].text === answer.trim();
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const check = process.argv[2] === "worker" ? workerRecovered : process.argv[2] === "night" ? nightRecovered : null;
    if (!check || process.argv.length !== 3) throw new Error();
    let size = 0;
    const chunks = [];
    for await (const chunk of process.stdin) {
      size += chunk.length;
      if (size > 1024 * 1024) throw new Error();
      chunks.push(chunk);
    }
    const input = new TextDecoder("utf-8", { fatal: true }).decode(Buffer.concat(chunks));
    if (!check(JSON.parse(input))) throw new Error();
    console.log("The recovery observations match the trial.");
  } catch {
    console.error("Expected worker or night and one matching recovery trial on stdin. See docs/CHECKPOINT_RECOVERY_TRIAL.md.");
    process.exitCode = 1;
  }
}
