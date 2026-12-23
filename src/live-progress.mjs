// One place for "something is running": builds, commands, downloads, timers. Any feature posts an
// item here and the LiveProgress box shows it, with a percentage and time left when those can be
// known. A percentage comes from the work itself or from how long the same work took before; with
// neither, only the elapsed time is shown.

const HISTORY_KEY = "consilium.live-progress.history";
const HISTORY_NAMES = 60;
const HISTORY_RUNS = 5;
/** How long a finished item stays before it leaves by itself. */
export const DONE_MS = 8_000;
export const FAILED_MS = 20_000;

const clamp = (value, low, high) => Math.min(high, Math.max(low, value));
const amount = (value) => typeof value === "number" && Number.isFinite(value);

function readHistory(storage) {
  try {
    const saved = JSON.parse(storage?.getItem(HISTORY_KEY) ?? "{}");
    if (!saved || typeof saved !== "object" || Array.isArray(saved)) return new Map();
    return new Map(Object.entries(saved)
      .filter(([, runs]) => Array.isArray(runs))
      .map(([name, runs]) => [name, runs.filter((ms) => amount(ms) && ms > 0).slice(-HISTORY_RUNS)]));
  } catch {
    return new Map();
  }
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length >> 1;
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

/**
 * item: { id, title, detail?, percent?, startedAt?, historyKey?, showAfterMs?, staleAfterMs?, endsAt? }
 * - percent      0-100, when the work reports it
 * - startedAt    leave out when it starts now; null when the real start is unknown
 * - historyKey   names work that repeats, so earlier runs can predict this one
 * - showAfterMs  keeps short work from flashing on screen
 * - staleAfterMs drops the item when its source stops posting updates
 * - endsAt       the time it should be over; without a percent the item is a timer
 */
export function createLiveProgress({ now = () => Date.now(), storage = null } = {}) {
  const items = new Map();
  const dismissed = new Set();
  const history = readHistory(storage);
  const observers = new Set();
  let snapshot = [];

  const publish = () => {
    snapshot = [...items.values()];
    for (const observer of observers) observer();
  };
  const remember = (name, ms) => {
    if (!name || !amount(ms) || ms <= 0) return;
    const runs = [...(history.get(name) ?? []), Math.round(ms)].slice(-HISTORY_RUNS);
    history.delete(name); // re-inserted last, so the oldest names are the ones dropped
    history.set(name, runs);
    while (history.size > HISTORY_NAMES) history.delete(history.keys().next().value);
    try { storage?.setItem(HISTORY_KEY, JSON.stringify(Object.fromEntries(history))); } catch { /* Estimates are optional. */ }
  };

  return {
    subscribe(observer) {
      observers.add(observer);
      return () => { observers.delete(observer); };
    },
    getSnapshot: () => snapshot,

    /** Adds an item, or updates the running one with the same id. */
    post(item) {
      const at = now();
      const known = items.get(item.id);
      const running = known?.state === "running" ? known : null;
      if (!running) dismissed.delete(item.id);
      const next = { ...running, ...item, state: "running", updatedAt: at };
      if (!running && item.startedAt === undefined) next.startedAt = at;
      if (running && item.startedAt === undefined) next.startedAt = running.startedAt;
      const runs = next.historyKey ? history.get(next.historyKey) : null;
      next.expectedMs = runs?.length ? median(runs) : null;
      items.set(item.id, next);
      publish();
    },

    /**
     * Ends an item. outcome: "success" | "failed" | "ended" (over, result unknown).
     * Only a success teaches the estimate, because a failure usually stops early.
     */
    finish(id, outcome = "success", { elapsedMs, detail } = {}) {
      const item = items.get(id);
      if (!item || item.state !== "running") return;
      const at = now();
      const took = amount(elapsedMs) ? elapsedMs : amount(item.startedAt) ? at - item.startedAt : null;
      if (outcome === "success") remember(item.historyKey, took);
      const visible = isVisible(item, at) && !dismissed.has(id);
      dismissed.delete(id);
      if (visible) items.set(id, { ...item, detail: detail ?? item.detail, state: outcome, endedAt: at, tookMs: took });
      else items.delete(id);
      publish();
    },

    /** Removes an item without a result; with `state`, only while it is in that state. */
    remove(id, state) {
      if (state && items.get(id)?.state !== state) return;
      dismissed.delete(id);
      if (items.delete(id)) publish();
    },

    /** The person closed it: a running item stays hidden until that run ends. */
    dismiss(id) {
      const item = items.get(id);
      if (!item) return;
      if (item.state === "running") {
        dismissed.add(id);
        items.set(id, { ...item, hidden: true });
      } else items.delete(id);
      publish();
    },

    /** Drops finished items that were shown long enough and running ones whose source went quiet. */
    sweep() {
      const at = now();
      let changed = false;
      for (const [id, item] of items) {
        const over = item.state === "running"
          ? amount(item.staleAfterMs) && at - item.updatedAt > item.staleAfterMs
          : at - item.endedAt > (item.state === "failed" ? FAILED_MS : DONE_MS);
        if (over) {
          items.delete(id);
          dismissed.delete(id);
          changed = true;
        }
      }
      if (changed) publish();
    },
  };
}

/** Whether an item has run long enough to be worth showing. */
export function isVisible(item, at) {
  if (item.hidden) return false;
  if (item.state !== "running" || !item.showAfterMs || !amount(item.startedAt)) return true;
  return at - item.startedAt >= item.showAfterMs;
}

/**
 * { percent, remainingMs, estimated, overdue }. `percent` is null when nothing supports one.
 * An estimate from earlier runs stops at 95%: only the work itself can say it is finished.
 */
export function estimate(item, at) {
  if (item.state !== "running") {
    return { percent: item.state === "success" ? 100 : null, remainingMs: null, estimated: false, overdue: false };
  }
  const elapsed = amount(item.startedAt) ? Math.max(0, at - item.startedAt) : null;
  if (amount(item.endsAt)) {
    const remainingMs = Math.max(0, item.endsAt - at);
    const total = amount(item.startedAt) ? item.endsAt - item.startedAt : 0;
    if (amount(item.percent)) {
      return { percent: clamp(item.percent, 0, 100), remainingMs, estimated: false, overdue: at > item.endsAt };
    }
    return { percent: total > 0 ? clamp((elapsed / total) * 100, 0, 100) : null, remainingMs, estimated: false, overdue: false };
  }
  if (amount(item.percent)) {
    const percent = clamp(item.percent, 0, 100);
    // Too early to project from: the first few percent say little about the rest.
    const remainingMs = elapsed !== null && elapsed >= 5_000 && percent >= 3 ? (elapsed * (100 - percent)) / percent : null;
    return { percent, remainingMs, estimated: false, overdue: false };
  }
  if (elapsed === null || !item.expectedMs) return { percent: null, remainingMs: null, estimated: false, overdue: false };
  const overdue = elapsed > item.expectedMs;
  return {
    percent: Math.min(95, (elapsed / item.expectedMs) * 100),
    remainingMs: overdue ? null : item.expectedMs - elapsed,
    estimated: true,
    overdue,
  };
}

export function duration(ms) {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  return minutes % 60 ? `${Math.floor(minutes / 60)} h ${minutes % 60} min` : `${minutes / 60} h`;
}

/** The line under an item's title, such as "72% · about 10 min left". */
export function statusText(item, at) {
  const took = amount(item.tookMs) ? ` in ${duration(item.tookMs)}` : "";
  if (item.state === "success") return `Finished${took}`;
  if (item.state === "failed") return amount(item.tookMs) ? `Failed after ${duration(item.tookMs)}` : "Failed";
  if (item.state === "ended") return "Ended";
  const { percent, remainingMs, estimated, overdue } = estimate(item, at);
  const timer = amount(item.endsAt) && !amount(item.percent);
  if (timer && remainingMs === 0) return "Time is up";
  const parts = [];
  if (percent !== null) parts.push(`${estimated ? "about " : ""}${Math.floor(percent)}%`);
  if (overdue) parts.push("taking longer than usual");
  else if (remainingMs !== null) {
    parts.push(timer ? `${duration(remainingMs)} left`
      : remainingMs < 10_000 ? "a few seconds left" : `about ${duration(remainingMs)} left`);
  }
  if (!parts.length || overdue) {
    parts.push(amount(item.startedAt) ? `running for ${duration(at - item.startedAt)}` : "running");
  }
  const text = parts.join(" · ");
  return text[0].toUpperCase() + text.slice(1);
}

const LONG_WORK = /^(?:cargo|npm|npx|pnpm|yarn|node|python3?|pytest|dotnet|msbuild|cmake|make|gradle|gradlew|xcodebuild|swift|go|docker|git (?:clone|fetch|pull|push)|gh run watch|pip3?|curl|tar)\b/i;

// A line that only stores a value says nothing about the work: `$w = 'C:\\build'` in PowerShell,
// `out="$HOME/log"` in a shell. A line that stores what a program printed is kept.
const STORES_A_VALUE = /^(?:\$[\w:]+\s*=\s*(?:['"\d@[]|\$(?:true|false|null|env:)\b)|[A-Za-z_]\w*=(?:"[^"]*"|'[^']*'|\S*)$)/i;

/**
 * Names a command box: the first line that starts a known build or tool, otherwise the first line
 * that is a command. `repeats` is true only for the former, whose timing is comparable.
 */
export function describeCommand(code) {
  const lines = code.split(/\r?\n/)
    .flatMap((line) => line.split(/&&|;|\|\|/))
    .map((line) => line.trim().replace(/^(?:\$\s+|sudo\s+|&\s+)/, "").replace(/\s+/g, " "))
    .filter((line) => line && !/^(?:#|::|rem\b|@?echo\b|cd\b|set\b|export\b|['"]|\W+$)/i.test(line) && !STORES_A_VALUE.test(line));
  const work = lines.find((line) => LONG_WORK.test(line));
  const line = work ?? lines[0] ?? "Command";
  return { title: line.length > 64 ? `${line.slice(0, 63)}…` : line, line, repeats: !!work };
}

let browserStorage = null;
try { browserStorage = globalThis.localStorage ?? null; } catch { /* Storage can be blocked. */ }
/** The app's shared list. Post to it from any feature. */
export const liveProgress = createLiveProgress({ storage: browserStorage });
