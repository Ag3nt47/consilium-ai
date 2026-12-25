// The window bridge: how a window an AI made (an HTML file open in the workspace) reads live
// Consilium data and sends something back. The window runs in a sandbox with no network, so
// until now it could only draw what was written into its own file. A task board or a dashboard
// needs the task list and what is running; this is the one door for that.
//
// The window talks with postMessage. Everything it sends is read here into one of four plain
// requests and nothing else, and everything it receives is built here from named fields, so a
// window never gets a file path, a token, a message or anything else the app happens to hold.
//
//   ask    { consilium: 1, id, ask: "tasks" }              -> one answer
//   watch  { consilium: 1, watch: ["tasks", "running"] }   -> an update whenever one changes
//   say    { consilium: 1, say: "text" }                   -> text in the message box, not sent
//   task   { consilium: 1, id, task: { op: "done", task: "#12" } }
//
// Reading needs the person's Allow, once per window, because a window that has data could
// carry it away by leaving for another address. Changing a task or filling the message box
// also needs the person to be working in that window.

export const BRIDGE_VERSION = 1;
export const BRIDGE_TOPICS = ["tasks", "ais", "running", "computer"];
export const MAX_SAY_CHARS = 2000;
export const MAX_TITLE_CHARS = 200;
export const WATCH_MS = 3000;
/** Changes one window may make in a minute; a loop in a window's script stops here. */
export const MAX_CHANGES_PER_MINUTE = 30;

/**
 * The message box after a window or a status box puts `said` in it. What the person had already
 * typed stays, with the new text on a line below; pressing the same button twice adds it once.
 */
export function addToDraft(draft, said) {
  const typed = draft.trimEnd();
  if (!typed) return said;
  if (typed === said || typed.endsWith(`\n${said}`)) return draft;
  return `${typed}\n${said}`;
}

const text = (value, max) => (typeof value === "string" ? value.replace(/\s+/g, " ").trim().slice(0, max) : "");
const requestId = (value) => (typeof value === "string" || typeof value === "number") && String(value).length <= 64 ? String(value) : null;
const taskRef = (value) => {
  const match = /^#?(\d{1,9})$/.exec(typeof value === "number" ? String(value) : typeof value === "string" ? value.trim() : "");
  return match ? `#${match[1]}` : null;
};
const PRIORITIES = ["low", "normal", "high"];

/** A task change a window may make. A window cannot drop or merge tasks: those lose work. */
export function taskChange(op, priorities = PRIORITIES) {
  if (!op || typeof op !== "object") return null;
  if (op.op === "add") {
    const title = text(op.title, MAX_TITLE_CHARS);
    if (!title) return null;
    return priorities.includes(op.priority) ? { op: "add", title, priority: op.priority } : { op: "add", title };
  }
  const task = taskRef(op.task);
  if (!task) return null;
  if (op.op === "done" || op.op === "reopen" || op.op === "take") return { op: op.op, task };
  if (op.op === "block") {
    const note = text(op.note, MAX_TITLE_CHARS);
    return note ? { op: "block", task, note } : { op: "block", task };
  }
  if (op.op === "hand") {
    const to = text(op.to, 64);
    return to ? { op: "hand", task, to } : null;
  }
  if (op.op === "priority") return priorities.includes(op.priority) ? { op: "priority", task, priority: op.priority } : null;
  return null;
}

/** Reads what a window sent into one request, or null when it is not for the bridge. */
export function readBridgeMessage(data) {
  if (!data || typeof data !== "object" || data.consilium !== BRIDGE_VERSION) return null;
  if (typeof data.ask === "string") {
    const id = requestId(data.id);
    return BRIDGE_TOPICS.includes(data.ask) && id !== null ? { kind: "ask", id, topic: data.ask } : { kind: "invalid", id, error: `Unknown topic. Ask for one of: ${BRIDGE_TOPICS.join(", ")}.` };
  }
  if (Array.isArray(data.watch)) {
    return { kind: "watch", topics: BRIDGE_TOPICS.filter((topic) => data.watch.includes(topic)) };
  }
  if (typeof data.say === "string") {
    const said = data.say.slice(0, MAX_SAY_CHARS).trim();
    return said ? { kind: "say", text: said } : null;
  }
  if (data.task !== undefined) {
    const id = requestId(data.id);
    const op = taskChange(data.task);
    return op ? { kind: "task", id, op } : { kind: "invalid", id, error: "That task change is not one a window can make. Use add, take, done, reopen, block, hand or priority." };
  }
  return null;
}

/** The task list as a window sees it. */
export function tasksForWindow(board, nameOf = (id) => id) {
  const tasks = Array.isArray(board?.tasks) ? board.tasks : [];
  return tasks.slice(0, 500).map((task) => ({
    id: task.id,
    title: text(task.title, MAX_TITLE_CHARS),
    status: task.status,
    owner: task.owner ?? null,
    ownerName: task.owner ? nameOf(task.owner) : null,
    priority: task.priority ?? "normal",
    effort: task.effort ?? null,
    note: task.note ? text(task.note, MAX_TITLE_CHARS) : null,
    updated: task.updated,
  }));
}

/** The council as a window sees it: who is in it and what each is doing now. */
export function aisForWindow(agents, activities = {}, conversation = null) {
  return (Array.isArray(agents) ? agents : []).filter((agent) => agent.member).slice(0, 64).map((agent) => {
    const activity = Object.values(activities).find((entry) => entry.agent === agent.id && (!conversation || entry.conversation === conversation));
    return {
      id: agent.id,
      name: agent.name,
      local: Boolean(agent.local_model),
      working: Boolean(activity),
      doing: activity ? text(activity.label, 120) : null,
      since: activity ? activity.started_at : null,
      plan: activity?.progress ? { done: activity.progress.completed, of: activity.progress.total } : null,
    };
  });
}

/** What is running, from the same list the progress pill draws. */
export function runningForWindow(items, at, estimate) {
  return (Array.isArray(items) ? items : []).filter((item) => !item.hidden).slice(0, 50).map((item) => {
    const guess = estimate ? estimate(item, at) : { percent: item.percent ?? null, remainingMs: null };
    return {
      id: item.id,
      title: text(item.title, MAX_TITLE_CHARS),
      detail: text(item.detail, MAX_TITLE_CHARS),
      state: item.state === "running" ? "running" : item.state === "failed" ? "failed" : "done",
      percent: typeof guess.percent === "number" ? Math.round(guess.percent) : null,
      secondsLeft: typeof guess.remainingMs === "number" ? Math.max(0, Math.round(guess.remainingMs / 1000)) : null,
      startedAt: item.startedAt ?? null,
    };
  });
}

/** This computer's load as a window sees it. */
export function computerForWindow(pressure) {
  if (!pressure) return null;
  return {
    cpu: Math.round(pressure.cpu_percent),
    memory: Math.round(pressure.memory_percent),
    cores: pressure.cores,
    memoryMb: pressure.total_memory_mb,
    freeMemoryMb: pressure.available_memory_mb ?? null,
    ais: pressure.agents ?? {},
  };
}

/**
 * Whether a port came from the version of the window that is meant to be open. `reported` is the
 * address of the page around the document (src-tauri/src/workspace_frame.html), which only that
 * page can set. When Consilium gives the window a new address, a page the old one went to may
 * still send its port; it must not be taken for the new file's.
 */
export function fromOpenAddress(reported, address) {
  if (typeof reported !== "string" || !address) return false;
  try { return new URL(reported).href === new URL(address).href; } catch { return false; }
}

/**
 * The line to the document in a window's frame. Each document sends a port of its own before its
 * scripts run (src-tauri/src/window_port.js). The frame's window object stays the same when the
 * page inside changes, so it cannot tell two pages apart; a port can, because it dies with its
 * document. A second port for the same address means the window went somewhere by itself, or
 * loaded again: `onAway` runs before anything the new document says is read.
 */
export function createWindowLine({ onMessage, onAway }) {
  let port = null;
  let opened = null;
  const close = () => {
    if (!port) return;
    port.onmessage = null;
    port.close();
    port = null;
  };
  return {
    connect(next, address) {
      const away = opened === address;
      opened = address;
      close();
      if (away) onAway();
      port = next;
      next.onmessage = (event) => { if (port === next) onMessage(event.data); };
    },
    send(message) { port?.postMessage(message); },
    close,
  };
}

/**
 * One window's side of the bridge, without a browser: `send` posts to the window, `sources`
 * read the app. Returns what to call with each message, on each tick, and when the window
 * loads again or closes.
 */
export function createWindowBridge({ send, sources, working = () => true, now = () => Date.now(), onAsk = () => {} }) {
  let allowed = false;
  let asked = false;
  let watching = [];
  let last = {};
  let changes = [];
  // Counts the documents this bridge has served: an answer still being read when the window
  // moves on is dropped, not handed to the page that opened after it.
  let page = 0;
  const waiting = [];

  const read = async (topic) => {
    if (topic === "tasks") return sources.tasks();
    if (topic === "ais") return sources.ais();
    if (topic === "running") return sources.running();
    return sources.computer();
  };
  const reply = (id, body) => send({ consilium: BRIDGE_VERSION, ...(id !== null ? { id } : {}), ...body });
  const answer = async (id, topic) => {
    const asker = page;
    try {
      const data = await read(topic);
      if (asker === page) reply(id, { ok: true, topic, data });
    } catch {
      if (asker === page) reply(id, { ok: false, error: `Consilium could not read ${topic}.` });
    }
  };
  const push = async () => {
    const watcher = page;
    for (const topic of watching) {
      let data;
      try { data = await read(topic); } catch { continue; }
      if (watcher !== page) return;
      const shape = JSON.stringify(data);
      if (shape === last[topic]) continue;
      last[topic] = shape;
      send({ consilium: BRIDGE_VERSION, topic, data });
    }
  };
  const needsAllow = (run) => {
    if (allowed) return run();
    waiting.push(run);
    if (waiting.length > 20) waiting.shift();
    if (!asked) { asked = true; onAsk(); }
  };
  const mayChange = () => {
    const at = now();
    changes = changes.filter((time) => at - time < 60_000);
    if (changes.length >= MAX_CHANGES_PER_MINUTE) return false;
    changes.push(at);
    return true;
  };

  return {
    get allowed() { return allowed; },
    get asked() { return asked; },
    receive(data) {
      const message = readBridgeMessage(data);
      if (!message) return;
      if (message.kind === "invalid") return reply(message.id, { ok: false, error: message.error });
      if (message.kind === "ask") return needsAllow(() => void answer(message.id, message.topic));
      if (message.kind === "watch") return needsAllow(() => { watching = message.topics; last = {}; void push(); });
      if (!working()) return reply(message.kind === "task" ? message.id : null, { ok: false, error: "Click in this window first: a window can change something only while you are working in it." });
      if (!mayChange()) return reply(message.kind === "task" ? message.id : null, { ok: false, error: "Too many changes in a minute." });
      if (message.kind === "say") return sources.say(message.text);
      const sender = page;
      return void Promise.resolve().then(() => sources.applyTask(message.op)).then(
        () => { if (sender === page) { reply(message.id, { ok: true }); void push(); } },
        (error) => { if (sender === page) reply(message.id, { ok: false, error: text(String(error?.message ?? error), 200) || "Consilium refused that change." }); },
      );
    },
    allow() {
      allowed = true;
      for (const run of waiting.splice(0)) run();
    },
    refuse() {
      waiting.splice(0);
      send({ consilium: BRIDGE_VERSION, ok: false, error: "Live data was not allowed for this window." });
    },
    tick() { if (allowed && watching.length) void push(); },
    /** The window loaded another page, or the same one again: it has to be allowed afresh. */
    reset() { page += 1; allowed = false; asked = false; watching = []; last = {}; waiting.splice(0); },
  };
}
