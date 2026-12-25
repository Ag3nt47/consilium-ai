// Research jobs: a piece of finding-out handed to one AI, once or as a routine.
//
// A job is a short form (what to find out, for which project, what to hand back, how often).
// It is sent to the chosen AI as an ordinary message in a conversation, so everything the AI
// does about it is in the chat and goes through the usual approvals. A routine is a job that is
// kept and sent again by itself: once a day, or each time Consilium starts.
//
// Routines are kept on this computer only (see `loadRoutines`), so a linked computer never
// sends the same routine a second time.

export const RESEARCH_KEY = "consilium.research.v1";
export const MAX_ROUTINES = 24;
export const MAX_TOPIC = 2000;
/** Routines sent by themselves in one check; the rest follow on the next, a minute later. */
export const MAX_AT_START = 6;
/** AIs one job can be given to. */
export const MAX_AGENTS = 6;
/** Runs remembered for one routine, newest first. */
export const MAX_RUNS = 12;

/** How often a job is sent. */
export const SCHEDULES = [
  { id: "once", label: "Once, now", note: "Sent now and not kept." },
  { id: "daily", label: "Every day", note: "Sent by itself once a day while Consilium is open: at the time you set, or the first time it is open that day." },
  { id: "start", label: "Every start", note: "Sent by itself each time Consilium starts." },
];

/** What the AI hands back. */
export const FORMATS = [
  { id: "summary", label: "A short summary", ask: "Hand back a short summary: the answer first, then what it rests on." },
  { id: "checklist", label: "A checklist", ask: "Hand back a checklist of what to do, most important first, each item with its reason." },
  { id: "compare", label: "A comparison", ask: "Hand back a comparison: the options side by side on the points that decide between them, then which you would pick and why." },
  { id: "status", label: "A status check", ask: "Hand back a status check: what is fine, what has changed since last time, and what needs attention. If nothing needs attention, say so in one line." },
];

const scheduleIds = SCHEDULES.map((s) => s.id);
const formatIds = FORMATS.map((f) => f.id);
const line = (value, max) => String(value ?? "").replace(/[\u0000-\u001f\u007f]+/g, " ").trim().slice(0, max);

/**
 * A job as it is kept and sent, or the reason it cannot be. Nothing is guessed: a missing AI,
 * topic or conversation is an error the form shows.
 */
export function normalizeJob(input) {
  const topic = String(input?.topic ?? "").replace(/\r\n?/g, "\n").replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, "").trim();
  if (Array.from(topic).length < 3) return { error: "Say what to find out." };
  if (Array.from(topic).length > MAX_TOPIC) return { error: `Keep it under ${MAX_TOPIC} characters. Put long material in a file and name the file.` };
  // One AI, or several who each answer on their own. Routines kept by 0.3.92 name one (`agent`).
  const named = Array.isArray(input?.agents) ? input.agents : [input?.agent];
  const agents = [...new Set(named.map((id) => line(id, 80)).filter(Boolean))].slice(0, MAX_AGENTS);
  if (!agents.length) return { error: "Choose an AI." };
  const conversation = line(input?.conversation, 80);
  if (!conversation) return { error: "Open a conversation for the answer to go to." };
  const schedule = scheduleIds.includes(input?.schedule) ? input.schedule : "once";
  const format = formatIds.includes(input?.format) ? input.format : "summary";
  const at = /^([01]\d|2[0-3]):[0-5]\d$/.test(String(input?.at ?? "")) && schedule === "daily" ? String(input.at) : "";
  const runs = (Array.isArray(input?.runs) ? input.runs : [])
    .filter((run) => run && Number.isFinite(run.at) && line(run.event, 80))
    .map((run) => ({ at: Number(run.at), event: line(run.event, 80) }))
    .slice(0, MAX_RUNS);
  return {
    job: {
      id: line(input?.id, 80) || "",
      agents,
      conversation,
      topic,
      project: line(input?.project, 400),
      format,
      schedule,
      at,
      weekdays: schedule === "daily" && input?.weekdays === true,
      runs,
      enabled: input?.enabled !== false,
      lastDay: line(input?.lastDay, 10),
      lastStart: line(input?.lastStart, 80),
      lastRun: Number.isFinite(input?.lastRun) ? Number(input.lastRun) : 0,
    },
  };
}

/** The message a job is sent as. The AI says what it understood, adjusts, then does it. */
export function researchMessage(job, { routine = false } = {}) {
  const format = FORMATS.find((f) => f.id === job.format) ?? FORMATS[0];
  const lines = [
    `Research job${routine ? ` (routine: ${scheduleWords(job)})` : ""}`,
    "",
    job.topic,
    "",
  ];
  if (job.project) lines.push(`Project: ${job.project}`);
  lines.push(format.ask);
  lines.push(
    "Before you start, say in one or two lines what you understood and anything you are changing about the job to do it well. Then carry it out; do not wait for a go-ahead.",
    "Say where each finding comes from. Say plainly what you could not find or check.",
  );
  if (job.agents.length > 1) lines.push("Several AIs have this job. Each answers on its own: do not wait for another's answer or build on it.");
  if (routine) lines.push("This is a routine. If nothing has changed since the last time it ran in this conversation, say so in one line and stop.");
  return lines.join("\n");
}

/** The local calendar day, for "once a day". */
export function localDay(date = new Date()) {
  const pad = (n) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Routines kept on this computer. Damaged or foreign data is dropped, never half-read. */
export function loadRoutines(storage) {
  let raw;
  try {
    raw = JSON.parse(storage?.getItem(RESEARCH_KEY) || "[]");
  } catch {
    return [];
  }
  if (!Array.isArray(raw)) return [];
  const out = [];
  const seen = new Set();
  for (const item of raw) {
    const { job } = normalizeJob(item);
    if (!job || !job.id || job.schedule === "once" || seen.has(job.id)) continue;
    seen.add(job.id);
    out.push(job);
    if (out.length === MAX_ROUTINES) break;
  }
  return out;
}

export function saveRoutines(storage, routines) {
  try {
    storage?.setItem(RESEARCH_KEY, JSON.stringify(routines.slice(0, MAX_ROUTINES)));
    return true;
  } catch {
    return false;
  }
}

/** Adds a routine or replaces the one with its id. Refused when the list is full. */
export function upsertRoutine(routines, job) {
  const at = routines.findIndex((r) => r.id === job.id);
  if (at >= 0) return { routines: routines.map((r, i) => (i === at ? job : r)) };
  if (routines.length >= MAX_ROUTINES) return { error: `There are already ${MAX_ROUTINES} routines. Delete one first.` };
  return { routines: [...routines, job] };
}

/** The AIs of a job that can take it now: in the council and available on this computer. */
export function ableAgents(job, agents) {
  return job.agents.filter((id) => agents.some((a) => a.id === id && a.member && a.available !== false));
}

/** Why a routine cannot run now, or "" when it can. With several AIs, one that can is enough. */
export function blockedReason(routine, agents, conversations) {
  if (!conversations.some((c) => c.id === routine.conversation)) return "Its conversation was deleted.";
  if (ableAgents(routine, agents).length) return "";
  const known = routine.agents.map((id) => agents.find((a) => a.id === id)).filter(Boolean);
  if (!known.length) return routine.agents.length > 1 ? "Its AIs are no longer here." : "Its AI is no longer here.";
  const first = known[0];
  return first.member ? `${first.name} is not available on this computer.` : `${first.name} is not in the council.`;
}

/** Whether a daily routine may be sent at this moment of this day. */
function dailyDue(routine, { today, minutes, weekday }) {
  if (routine.lastDay === today) return false;
  if (routine.weekdays && (weekday === 0 || weekday === 6)) return false;
  if (!routine.at) return true;
  const [hours, mins] = routine.at.split(":").map(Number);
  return minutes >= hours * 60 + mins;
}

/** The clock of `date` as the due check wants it. */
export function clock(date = new Date()) {
  return { today: localDay(date), minutes: date.getHours() * 60 + date.getMinutes(), weekday: date.getDay() };
}

/**
 * The routines to send by themselves now: switched on, able to run, and not yet sent today
 * (daily) or in this start of the app (every start). At most `MAX_AT_START`.
 */
export function dueRoutines(routines, { today, startId, agents, conversations, minutes = 24 * 60, weekday = 1 }) {
  return routines
    .filter((r) => r.enabled && !blockedReason(r, agents, conversations))
    .filter((r) => (r.schedule === "daily" ? dailyDue(r, { today, minutes, weekday }) : r.schedule === "start" ? r.lastStart !== startId : false))
    .slice(0, MAX_AT_START);
}

/** The list after `id` was sent as the message `event`, which is remembered so it can be opened. */
export function markRun(routines, id, { today, startId, now, event = "" }) {
  return routines.map((r) => (r.id !== id ? r : {
    ...r,
    lastDay: today,
    lastStart: startId,
    lastRun: now,
    runs: event ? [{ at: now, event }, ...(r.runs ?? [])].slice(0, MAX_RUNS) : r.runs ?? [],
  }));
}

/** "Every day at 09:00, weekdays", in plain words. */
export function scheduleWords(routine) {
  if (routine.schedule === "start") return "every start";
  if (routine.schedule !== "daily") return "once";
  return `${routine.weekdays ? "weekdays" : "every day"}${routine.at ? ` at ${routine.at}` : ""}`;
}

/** "Claude", "Claude and Gemini", "Claude, Gemini and Qwen". */
export function namesWords(names) {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** "today", "yesterday" or a date, for a routine's last run. */
export function lastRunWords(routine, today) {
  if (!routine.lastRun) return "not sent yet";
  if (routine.lastDay === today) return "sent today";
  return `last sent ${routine.lastDay}`;
}
