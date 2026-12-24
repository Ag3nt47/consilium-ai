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
/** Routines sent by themselves in one start of the app; the rest wait for the next start. */
export const MAX_AT_START = 6;

/** How often a job is sent. */
export const SCHEDULES = [
  { id: "once", label: "Once, now", note: "Sent now and not kept." },
  { id: "daily", label: "Every day", note: "Sent by itself the first time Consilium is open each day." },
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
  const agent = line(input?.agent, 80);
  if (!agent) return { error: "Choose an AI." };
  const conversation = line(input?.conversation, 80);
  if (!conversation) return { error: "Open a conversation for the answer to go to." };
  const schedule = scheduleIds.includes(input?.schedule) ? input.schedule : "once";
  const format = formatIds.includes(input?.format) ? input.format : "summary";
  return {
    job: {
      id: line(input?.id, 80) || "",
      agent,
      conversation,
      topic,
      project: line(input?.project, 400),
      format,
      schedule,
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
  const how = SCHEDULES.find((s) => s.id === job.schedule) ?? SCHEDULES[0];
  const lines = [
    `Research job${routine ? ` (routine: ${how.label.toLowerCase()})` : ""}`,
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

/** Why a routine cannot run now, or "" when it can. */
export function blockedReason(routine, agents, conversations) {
  const agent = agents.find((a) => a.id === routine.agent);
  if (!agent) return "Its AI is no longer here.";
  if (!agent.member) return `${agent.name} is not in the council.`;
  if (agent.available === false) return `${agent.name} is not available on this computer.`;
  if (!conversations.some((c) => c.id === routine.conversation)) return "Its conversation was deleted.";
  return "";
}

/**
 * The routines to send by themselves now: switched on, able to run, and not yet sent today
 * (daily) or in this start of the app (every start). At most `MAX_AT_START`.
 */
export function dueRoutines(routines, { today, startId, agents, conversations }) {
  return routines
    .filter((r) => r.enabled && !blockedReason(r, agents, conversations))
    .filter((r) => (r.schedule === "daily" ? r.lastDay !== today : r.schedule === "start" ? r.lastStart !== startId : false))
    .slice(0, MAX_AT_START);
}

/** The list after `id` was sent. */
export function markRun(routines, id, { today, startId, now }) {
  return routines.map((r) => (r.id === id ? { ...r, lastDay: today, lastStart: startId, lastRun: now } : r));
}

/** "today", "yesterday" or a date, for a routine's last run. */
export function lastRunWords(routine, today) {
  if (!routine.lastRun) return "not sent yet";
  if (routine.lastDay === today) return "sent today";
  return `last sent ${routine.lastDay}`;
}
