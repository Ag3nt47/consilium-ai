// The local work log, as the Local AIs window shows it.
//
// Consilium keeps one line for every turn a local AI takes (`local_work_log.rs` writes them to
// `logs/local-work.jsonl` in its data folder). This is the arithmetic and the wording the window
// puts on top of those lines: a summary for each model, the filters, and the plain text the Copy
// button hands over. Nothing here reads or writes the log, and nothing is guessed: a turn with
// no speed or no thinking is counted as having none.

/** Rows shown at once, newest first. */
export const SHOWN_ROWS = 100;
/** Turns that went wrong listed in the copied summary. */
export const COPIED_TROUBLE = 20;

/** How a turn ended, in the order the filter lists them. */
export const OUTCOMES = [
  { id: "answered", label: "Answered" },
  { id: "handed_over", label: "Handed over" },
  { id: "stopped", label: "Stopped" },
  { id: "timed_out", label: "Timed out" },
  { id: "error", label: "Error" },
];

/** What Consilium corrected, in words. The names are the ones `local_work_log.rs` writes. */
const CORRECTIONS = {
  stuck: "kept retrying a command that failed",
  repeat: "ran a command it had already run",
  survey: "started reading the whole project",
  looking: "kept looking without acting",
  asking: "asked instead of working",
  rambling: "wrote a plan instead of working",
  echo: "repeated its last message",
  plan_mode: "tried to change something in plan mode",
  debug_mode: "changed a file before reproducing the failure",
  misfit: "wrote an edit that did not fit the file",
  task_report: "gave an unreadable task update",
  held: "had commands held after a second try",
  empty_reply: "answered with nothing to post",
  check_failed: "reported work finished that failed a check",
  command_batch: "posted several command boxes at once",
  task_example: "suggested a task change outside the request",
  answer_only: "suggested a command when asked for an answer without commands",
  missing_checkout: "tried to pull updates outside a Git checkout",
  bare_request: "asked a question that named no task or command",
  decided_request: "asked something already answered",
  protocol_box: "put a Consilium directive in a command box",
  denied_command: "repeated a command that was denied",
  mcp_call: "wrote an MCP tool call that could not be made",
};

const list = (turns) => (Array.isArray(turns) ? turns.filter((turn) => turn && typeof turn === "object") : []);
const number = (value) => (typeof value === "number" && Number.isFinite(value) ? value : null);

export function outcomeLabel(id) {
  return OUTCOMES.find((outcome) => outcome.id === id)?.label ?? String(id ?? "Unknown");
}

/** A correction's name in words; a name this build does not know is shown as it is. */
export function correctionLabel(key) {
  return CORRECTIONS[key] ?? String(key ?? "").replace(/_/g, " ");
}

/** A turn that answered with nothing sent back, held or handed over. */
export function wentCleanly(turn) {
  return turn?.outcome === "answered" && !(Array.isArray(turn.corrections) && turn.corrections.length);
}

/** The models in the log, the busiest first. */
export function modelsOf(turns) {
  const counts = new Map();
  for (const turn of list(turns)) counts.set(String(turn.model ?? ""), (counts.get(String(turn.model ?? "")) ?? 0) + 1);
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([model]) => model);
}

/** The turns of one model, one ending, or both; "" leaves that filter open. */
export function filterTurns(turns, { model = "", outcome = "" } = {}) {
  return list(turns).filter((turn) => (!model || turn.model === model) && (!outcome || turn.outcome === outcome));
}

/** The middle value, so one model load or one very long reply does not set the "typical" figure. */
export function median(values) {
  const sorted = (Array.isArray(values) ? values : []).filter((value) => number(value) !== null).sort((a, b) => a - b);
  if (!sorted.length) return null;
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

/**
 * One line of figures for each model, the busiest first. `speed` and `wait` are medians over
 * the turns that have them, and null when none does. A correction is counted once for a turn,
 * however often it happened in it; a tie goes to the name that sorts first, so the summary is
 * the same every time.
 */
export function summarize(turns) {
  // Exact results are in the activity list but have no inference to measure.
  const all = list(turns).filter((turn) => !turn.super_harness?.direct);
  return modelsOf(all).map((model) => {
    const mine = all.filter((turn) => String(turn.model ?? "") === model);
    const count = (outcome) => mine.filter((turn) => turn.outcome === outcome).length;
    const clean = mine.filter(wentCleanly).length;
    const corrections = new Map();
    for (const turn of mine) {
      for (const key of new Set(Array.isArray(turn.corrections) ? turn.corrections : [])) corrections.set(key, (corrections.get(key) ?? 0) + 1);
    }
    const top = [...corrections.entries()].sort((a, b) => b[1] - a[1] || String(a[0]).localeCompare(String(b[0])))[0];
    return {
      model,
      computers: [...new Set(mine.map((turn) => String(turn.computer ?? "")).filter(Boolean))].sort(),
      turns: mine.length,
      clean,
      cleanShare: mine.length ? clean / mine.length : 0,
      speed: median(mine.map((turn) => turn.tokens_per_second)),
      wait: median(mine.filter((turn) => turn.outcome === "answered" || turn.outcome === "handed_over").map((turn) => turn.duration_ms)),
      handovers: count("handed_over"),
      stopped: count("stopped"),
      failed: count("error") + count("timed_out"),
      thought: mine.filter((turn) => number(turn.thinking_chars) > 0).length,
      topCorrection: top ? { key: top[0], turns: top[1] } : null,
    };
  });
}

export function percentWords(share) {
  return `${Math.round((number(share) ?? 0) * 100)}%`;
}

/** "0.8 s", "42 s", "3 min 05 s". */
export function durationWords(ms) {
  const value = number(ms);
  if (value === null || value < 0) return "";
  if (value < 10_000) return `${(value / 1000).toFixed(1)} s`;
  const seconds = Math.round(value / 1000);
  return seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min ${String(seconds % 60).padStart(2, "0")} s`;
}

/** "38 tokens/s", or "" when the turn has no speed. */
export function speedWords(tokensPerSecond) {
  const value = number(tokensPerSecond);
  if (value === null || value <= 0) return "";
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} tokens/s`;
}

/** "2026-12-25 14:02", in this computer's time. */
export function stamp(ts) {
  const date = new Date(number(ts) ?? 0);
  const two = (value) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())} ${two(date.getHours())}:${two(date.getMinutes())}`;
}

const plural = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;
const oneLine = (text, max) => {
  const flat = String(text ?? "").replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max)}…` : flat;
};

/** One model's figures as a sentence or two. */
export function summaryLine(row) {
  const where = row.computers.length ? ` on ${row.computers.join(", ")}` : "";
  const parts = [`${row.clean} of ${plural(row.turns, "turn")} answered with nothing corrected or handed over (${percentWords(row.cleanShare)})`];
  const speed = speedWords(row.speed);
  parts.push(speed ? `typical speed ${speed}` : "no speed reported");
  if (row.wait !== null) parts.push(`typical wait ${durationWords(row.wait)}`);
  parts.push(plural(row.handovers, "hand-over"));
  if (row.stopped) parts.push(`${row.stopped} stopped`);
  if (row.failed) parts.push(`${row.failed} failed or timed out`);
  parts.push(row.topCorrection
    ? `most frequent correction: ${correctionLabel(row.topCorrection.key)} (${plural(row.topCorrection.turns, "turn")})`
    : "no corrections");
  return `${row.model}${where}: ${parts.join("; ")}.`;
}

/**
 * The summary as plain text, to paste to an AI or into a note: what the figures cover, a line
 * for each model, then the newest turns that did not go cleanly with what happened in each.
 * The thinking is left out; it is in the window and in the log file.
 */
export function summaryText(turns, { kept } = {}) {
  const all = list(turns);
  if (!all.length) return "Consilium local AI work log: no turns are logged.";
  const times = all.map((turn) => number(turn.ts) ?? 0);
  const total = number(kept) !== null && kept > all.length ? ` of ${kept} kept` : "";
  const lines = [
    `Consilium local AI work log: ${plural(all.length, "turn")}${total}, ${stamp(Math.min(...times))} to ${stamp(Math.max(...times))}.`,
    "Speeds marked wall clock are the reply's tokens over the whole wait, which includes reading the prompt.",
    "",
    ...summarize(all).map(summaryLine),
  ];
  const trouble = all.filter((turn) => !wentCleanly(turn)).sort((a, b) => (number(b.ts) ?? 0) - (number(a.ts) ?? 0)).slice(0, COPIED_TROUBLE);
  if (trouble.length) {
    lines.push("", `Newest turns that did not go cleanly (${trouble.length}):`);
    for (const turn of trouble) {
      const what = [...(Array.isArray(turn.steps) ? turn.steps : []), turn.error ? `Error: ${turn.error}` : ""].filter(Boolean).map((step) => oneLine(step, 240));
      const speed = speedWords(turn.tokens_per_second);
      const cost = [durationWords(turn.duration_ms), speed && `${speed}${turn.speed_from === "wall_clock" ? " (wall clock)" : ""}`].filter(Boolean).join(", ");
      lines.push(`- ${stamp(turn.ts)} ${turn.model} [${outcomeLabel(turn.outcome)}${cost ? `, ${cost}` : ""}] asked: ${oneLine(turn.asked, 160) || "(nothing recorded)"}`);
      for (const step of what) lines.push(`    ${step}`);
    }
  }
  return lines.join("\n");
}
