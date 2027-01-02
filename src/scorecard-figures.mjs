// The scorecard, as its window shows it.
//
// Consilium counts what each AI did on this computer from records it already keeps
// (`scorecard.rs`): answers, tokens, task-board notes, command results and how long turns took.
// This is the arithmetic and the wording the window puts on top of those counts: the middle and
// the slow end of the times, the shares, the rule for when there are too few to say, the
// suggestion and the plain text the Copy button hands over. Nothing here reads a record, and
// nothing is guessed: a figure that rests on too few samples is said to, not shown as a rate.

import { durationWords, median, speedWords, stamp } from "./local-work-log.mjs";

/** The fewest samples a share or a typical time is shown for. Below it the window says so. */
export const MIN_SAMPLES = 5;
/** The slow end of the times needs more: among fewer than ten, the slowest tenth is one turn. */
export const MIN_TAIL_SAMPLES = 10;
export const TOO_FEW = "too few to say";
const TOO_FEW_SENTENCE = "Too few to say";
/** Said once in the window and in the copied summary, so no figure is read as a ranking. */
export const FAIRNESS =
  "Different AIs are given different work, so these figures are not a fair ranking: compare them within one project, and read a share together with the number of tasks behind it.";

export const TASK_KINDS = Object.freeze({
  all: "All tasks", code: "Code", data: "Data", reason: "Reasoning", writing: "Writing", general: "Other", unknown: "Unavailable",
});

/** The windows the person can choose, shortest first. `words` reads on from "… finished 3 tasks". */
export const WINDOWS = [
  { id: "today", label: "Today", days: 1, words: "today" },
  { id: "7d", label: "7 days", days: 7, words: "over the last 7 days" },
  { id: "30d", label: "30 days", days: 30, words: "over the last 30 days" },
];

const number = (value) => (typeof value === "number" && Number.isFinite(value) ? value : null);
const count = (value) => Math.max(0, Math.floor(number(value) ?? 0));
const numbers = (values) => (Array.isArray(values) ? values.filter((value) => number(value) !== null && value >= 0) : []);
const plural = (n, one, many = `${one}s`) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
const percent = (share) => `${Math.round(share * 100)}%`;

export function windowOf(id) {
  return WINDOWS.find((window) => window.id === id) ?? WINDOWS[1];
}

/**
 * When a window begins, in this computer's time: midnight today for "today", and midnight six
 * days earlier for "7 days", so a window is whole days and does not move while it is open.
 */
export function windowStart(id, now = Date.now()) {
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  start.setDate(start.getDate() - (windowOf(id).days - 1));
  return start.getTime();
}

/** The value a tenth of the turns were slower than (for `share` 0.9), by the nearest-rank rule. */
export function percentile(values, share) {
  const sorted = numbers(values).sort((a, b) => a - b);
  if (!sorted.length) return null;
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil(share * sorted.length) - 1))];
}

/** Whether `samples` are enough to show a share or a typical value. */
export function enough(samples, min = MIN_SAMPLES) {
  return count(samples) >= min;
}

/** "14 of 16 (88%)", or "too few to say (2 of 3)" below the minimum, or "none". */
export function shareWords(part, whole, min = MIN_SAMPLES) {
  const [some, all] = [count(part), count(whole)];
  if (!all) return "none";
  return enough(all, min) ? `${some} of ${all} (${percent(some / all)})` : `${TOO_FEW} (${some} of ${all})`;
}

/** "1.2M", "45.3k", "812": a token total short enough for a table cell. */
export function compact(value) {
  const n = count(value);
  if (n >= 999_950) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 10_000) return `${Math.round(n / 1000)}k`;
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

/**
 * One AI's figures from its counts. A share or a typical value is null when it rests on fewer
 * than the minimum of samples; the counts beside it are always given, so the window can say how
 * many there were.
 */
export function scoreRow(facts, taskKind = "all") {
  const f = facts && typeof facts === "object" ? facts : {};
  const waits = numbers(f.waits_ms);
  const speeds = numbers(f.speeds).filter((speed) => speed > 0);
  // Only board notes can be matched to task numbers. Other measurements cover the entire window.
  const filtered = taskKind !== "all" && Object.hasOwn(TASK_KINDS, taskKind);
  const tasks = filtered ? f.task_kinds?.[taskKind] ?? (taskKind === "unknown" && !f.task_kinds ? f : {}) : f;
  const taken = count(tasks.tasks_taken);
  const finished = Math.min(taken, count(tasks.tasks_finished));
  const [succeeded, failed, unknown] = [count(f.commands_succeeded), count(f.commands_failed), count(f.commands_unknown)];
  // A share of failures is taken over the boxes whose ending is known.
  const judged = succeeded + failed;
  const localTurns = count(f.local_turns);
  const row = {
    agent: String(f.agent ?? ""),
    models: Array.isArray(f.models) ? f.models.map(String) : [],
    answered: count(f.answered),
    couldNotAnswer: count(f.could_not_answer),
    timedTurns: waits.length,
    typicalWait: enough(waits.length) ? median(waits) : null,
    slowWait: enough(waits.length, MIN_TAIL_SAMPLES) ? percentile(waits, 0.9) : null,
    inputTokens: count(f.input_tokens),
    outputTokens: count(f.output_tokens),
    tokenTurns: count(f.token_turns),
    tasksTaken: taken,
    tasksFinished: finished,
    tasksHandedOn: count(tasks.tasks_handed_on),
    tasksBlocked: count(tasks.tasks_blocked),
    tasksReopened: count(tasks.tasks_reopened),
    finishedShare: enough(taken) ? finished / taken : null,
    commandsRun: judged + unknown,
    commandsJudged: judged,
    commandsFailed: failed,
    commandsDenied: count(f.commands_denied),
    failedShare: enough(judged) ? failed / judged : null,
    localTurns,
    localCorrected: count(f.local_corrected),
    localHandedOver: count(f.local_handed_over),
    localChecksFailed: count(f.local_checks_failed),
    correctedShare: enough(localTurns) ? Math.min(localTurns, count(f.local_corrected)) / localTurns : null,
    speedTurns: speeds.length,
    typicalSpeed: enough(speeds.length) ? median(speeds) : null,
  };
  row.empty = !(row.answered || row.couldNotAnswer || row.timedTurns || row.tokenTurns || taken || row.commandsRun || row.commandsDenied || localTurns);
  return row;
}

/**
 * A row for each member of the council, in the council's order, whether or not anything is
 * recorded for it, and the ids of AIs that have records but are not in this council.
 */
export function scoreRows(facts, memberIds, taskKind = "all") {
  const all = (Array.isArray(facts) ? facts : []).filter((item) => item && typeof item === "object");
  const members = Array.isArray(memberIds) ? memberIds.map(String) : [];
  return {
    rows: members.map((id) => scoreRow(all.find((item) => item.agent === id) ?? { agent: id }, taskKind)),
    others: all.map((item) => String(item.agent)).filter((id) => !members.includes(id)).sort(),
  };
}

/** What each cell of the table says: a main figure, and a note with what it rests on. */
export function turnsCell(row) {
  if (!row.answered && !row.couldNotAnswer) return { main: "none", note: "" };
  return { main: `${row.answered.toLocaleString("en-US")} answered`, note: row.couldNotAnswer ? `${row.couldNotAnswer} could not answer` : "" };
}

export function timeCell(row) {
  if (!row.timedTurns) return { main: "not timed", note: "" };
  const turns = plural(row.timedTurns, "timed turn");
  if (row.typicalWait === null) return { main: TOO_FEW, note: `${turns}; ${MIN_SAMPLES} needed` };
  const slow = row.slowWait === null ? `slow end needs ${MIN_TAIL_SAMPLES} turns` : `one in ten took ${durationWords(row.slowWait)} or more`;
  return { main: `${durationWords(row.typicalWait)} typical`, note: `${slow}; ${turns}` };
}

export function tokensCell(row) {
  if (!row.tokenTurns) return { main: "not reported", note: "" };
  return { main: `${compact(row.inputTokens)} in, ${compact(row.outputTokens)} out`, note: `${plural(row.tokenTurns, "turn")} reported` };
}

export function tasksCell(row) {
  if (!row.tasksTaken) return { main: "none taken", note: "" };
  const rest = [
    row.tasksHandedOn ? `${row.tasksHandedOn} handed on` : "",
    row.tasksBlocked ? `${row.tasksBlocked} blocked` : "",
    row.tasksReopened ? `${row.tasksReopened} reopened after done` : "",
  ].filter(Boolean);
  if (row.finishedShare === null) {
    return { main: TOO_FEW, note: [`${row.tasksFinished} of ${row.tasksTaken} finished; ${MIN_SAMPLES} tasks needed`, ...rest].join("; ") };
  }
  return { main: `${row.tasksFinished} of ${row.tasksTaken} finished (${percent(row.finishedShare)})`, note: rest.join("; ") };
}

export function commandsCell(row) {
  if (!row.commandsRun && !row.commandsDenied) return { main: "none", note: "" };
  const failed = !row.commandsJudged
    ? ""
    : row.failedShare === null
      ? `${row.commandsFailed} of ${row.commandsJudged} ended in an error (${TOO_FEW} as a share)`
      : `${row.commandsFailed} ended in an error (${percent(row.failedShare)})`;
  return { main: `${row.commandsRun.toLocaleString("en-US")} run`, note: [failed, row.commandsDenied ? `${row.commandsDenied} denied` : ""].filter(Boolean).join("; ") };
}

/** The work log's figures, for a local AI; a cloud AI has none. */
export function localCell(row) {
  if (!row.localTurns) return { main: "", note: "" };
  const speed = row.typicalSpeed === null
    ? (row.speedTurns ? `speed: ${TOO_FEW} (${plural(row.speedTurns, "turn")})` : "no speed reported")
    : `${speedWords(row.typicalSpeed)} typical`;
  const corrected = row.correctedShare === null
    ? `${row.localCorrected} of ${row.localTurns} corrected (${TOO_FEW} as a share)`
    : `${row.localCorrected} of ${row.localTurns} corrected (${percent(row.correctedShare)})`;
  return {
    main: speed,
    note: [corrected, `${plural(row.localHandedOver, "hand-over")}`, row.localChecksFailed ? `${row.localChecksFailed} failed a check` : ""].filter(Boolean).join("; "),
  };
}

/**
 * The range a share of `part` in `whole` could plausibly lie in, by Wilson's rule at 90%. Two
 * shares whose ranges do not overlap differ by more than chance would usually produce.
 */
export function plausibleRange(part, whole) {
  const [k, n] = [count(part), count(whole)];
  if (!n) return [0, 1];
  const z = 1.645;
  const p = Math.min(k, n) / n;
  const middle = (p + (z * z) / (2 * n)) / (1 + (z * z) / n);
  const half = (z * Math.sqrt((p * (1 - p)) / n + (z * z) / (4 * n * n))) / (1 + (z * z) / n);
  return [Math.max(0, middle - half), Math.min(1, middle + half)];
}

const listed = (parts) => (parts.length <= 1 ? parts.join("") : `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`);

/**
 * What the figures support saying about who has finished the tasks it took, in plain words.
 * `rows` are the council's rows for one scope; `names` maps an AI's id to its name; `project`
 * is the project's name when the rows are one project's. `ahead` is the AI whose record is
 * ahead by more than chance would usually explain, or null. This is only ever shown: it never
 * changes who a message goes to.
 */
export function suggestion(rows, { names = {}, project = null, window = "7d" } = {}) {
  const all = (Array.isArray(rows) ? rows : []).filter((row) => row && typeof row === "object");
  const name = (row) => names[row.agent] ?? row.agent;
  const where = project ? `In ${project}` : "Across every project on this computer";
  const here = project ? "in this project" : "on this computer";
  const when = windowOf(window).words;
  const counted = all.filter((row) => enough(row.tasksTaken)).sort((a, b) => b.finishedShare - a.finishedShare || b.tasksTaken - a.tasksTaken);
  const few = all.filter((row) => !enough(row.tasksTaken));
  const fewWords = () => listed(few.map((row) => `${name(row)} with ${row.tasksTaken || "none"}`));
  const lines = [];
  let ahead = null;
  if (!counted.length) {
    lines.push(all.some((row) => row.tasksTaken)
      ? `${TOO_FEW_SENTENCE}: no AI in this council has taken ${MIN_SAMPLES} or more tasks ${here} ${when} (${fewWords()}).`
      : `${TOO_FEW_SENTENCE}: no AI in this council has taken a task ${here} ${when}.`);
  } else {
    const [first, ...others] = counted;
    const record = [`${name(first)} finished ${first.tasksFinished} of the ${first.tasksTaken} tasks it took`, ...others.map((row) => `${name(row)} ${row.tasksFinished} of ${row.tasksTaken}`)];
    lines.push(`${where} ${when}, ${record.join("; ")}.`);
    if (!others.length) {
      lines.push(few.length
        ? `No other AI in this council has taken ${MIN_SAMPLES} or more tasks ${here}, so there is nothing to compare it with (${fewWords()}).`
        : "It is the only AI in this council, so there is nothing to compare it with.");
    } else {
      // Two shares differ by more than chance when the ranges they could plausibly lie in do
      // not overlap. An AI is only named as ahead when that holds against every other one.
      const [low] = plausibleRange(first.tasksFinished, first.tasksTaken);
      const behind = others.filter((row) => plausibleRange(row.tasksFinished, row.tasksTaken)[1] < low);
      const close = others.filter((row) => !behind.includes(row));
      if (behind.length) {
        lines.push(`${name(first)}'s record on tasks ${here} is ahead of ${listed(behind.map((row) => `${name(row)}'s`))} by more than chance would usually explain with this many tasks.`);
      }
      if (!close.length) {
        ahead = first.agent;
      } else if (close.every((row) => row.finishedShare === first.finishedShare)) {
        lines.push(`${listed([first, ...close].map(name))} are level, so these figures do not pick one.`);
      } else {
        lines.push(`The gap between ${name(first)} and ${close.length > 1 ? "each of " : ""}${listed(close.map(name))} is small enough to be chance with this many tasks, so these figures do not pick between them.`);
      }
      if (few.length) lines.push(`${TOO_FEW_SENTENCE} for the rest, which took fewer than ${MIN_SAMPLES} tasks: ${fewWords()}.`);
    }
  }
  const timed = all.filter((row) => row.typicalWait !== null).sort((a, b) => a.typicalWait - b.typicalWait);
  if (timed.length >= 2) {
    lines.push(`Typical time to answer ${here}: ${timed.map((row) => `${name(row)} ${durationWords(row.typicalWait)} (${plural(row.timedTurns, "turn")})`).join("; ")}.`);
  }
  return { lines, ahead };
}

/** One AI's figures as labelled lines, for the copied summary. */
export function summaryLines(row, displayName) {
  if (row.empty) return [`${displayName}: nothing recorded.`];
  const cell = (label, { main, note }) => `  ${label}: ${main}${note ? ` (${note})` : ""}`;
  const lines = [`${displayName}${row.models.length ? ` [${row.models.join(", ")}]` : ""}:`];
  lines.push(cell("Turns", turnsCell(row)), cell("Time to answer", timeCell(row)), cell("Tokens", tokensCell(row)));
  lines.push(cell("Tasks", tasksCell(row)), cell("Command boxes", commandsCell(row)));
  if (row.localTurns) lines.push(cell("Local work log", localCell(row)));
  return lines;
}

/**
 * The scorecard as plain text, to paste into a note or to an AI: what it covers, a block for
 * each AI of the council, the suggestion and what the figures do and do not mean. It holds
 * counts only: no message, no request and no folder path.
 */
export function summaryText(report, { memberIds = [], names = {}, scope = "all", window = "7d", taskKind = "all" } = {}) {
  if (!report || typeof report !== "object") return "Consilium scorecard: nothing was read.";
  const project = scope === "project" && report.project ? report.project : null;
  const { rows, others } = scoreRows(project ? report.here : report.overall, memberIds, taskKind);
  const read = report.read ?? {};
  const omitted = count(read.conversations_left_out);
  const shortened = count(read.logs_shortened);
  const what = project ? `conversations in the project ${project}`
    : omitted ? "conversations included in the scan on this computer" : "every conversation on this computer";
  const lines = [
    `Consilium scorecard: ${what}, ${stamp(report.from)} to ${stamp(report.to)}.`,
    ...(taskKind !== "all" && Object.hasOwn(TASK_KINDS, taskKind)
      ? [`Only task counts and completion comparisons are filtered to “${TASK_KINDS[taskKind]}”, estimated from current board titles.`] : []),
    `Built on this computer from ${plural(count(read.conversations), "conversation")}, ${plural(count(read.cloud_turns), "timed cloud turn")} and ${plural(count(read.local_turns), "logged local turn")}.`,
    ...(omitted ? [`Read limit reached. ${plural(omitted, "conversation")} left out of the scan.`] : []),
    ...(shortened ? [`Only the newest part of ${plural(shortened, "conversation")} was read.`] : []),
    `A share or a typical time is given for ${MIN_SAMPLES} samples or more (${MIN_TAIL_SAMPLES} for the slow end); below that it reads "${TOO_FEW}".`,
    "No cost is shown: Consilium holds no price for any AI.",
    "",
  ];
  for (const row of rows) lines.push(...summaryLines(row, names[row.agent] ?? row.agent), "");
  if (others.length) lines.push(`Not in this council, with records in the window: ${others.map((id) => names[id] ?? id).join(", ")}.`, "");
  lines.push(...suggestion(rows, { names, project, window }).lines, "", FAIRNESS);
  return lines.join("\n");
}
