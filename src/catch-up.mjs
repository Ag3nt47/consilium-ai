// The briefing for a person who was away (src-tauri/src/catch_up.rs reads the records).

/** A shorter absence is a coffee, not something to be briefed about. */
export const AWAY_MS = 20 * 60_000;

/** The moment the person was last here, when that is long enough ago to tell them about it. */
export function awaySince(lastSeen, now) {
  const seen = Number(lastSeen);
  return Number.isFinite(seen) && seen > 0 && now - seen >= AWAY_MS ? seen : null;
}

/** How often being here is written down. */
const HERE_MS = 30_000;

/**
 * Keeps when the person was last here. `here` is called at each sign of them and answers the
 * moment to brief them from, or null. A briefing they have not opened yet is carried on by the
 * next absence, not replaced by it, until `told`.
 */
export function createPresence({ read, write }) {
  let noted = -Infinity;
  let untold = null;
  return {
    here(now) {
      if (now >= noted && now - noted < HERE_MS) return null;
      noted = now;
      const away = awaySince(read(), now);
      write(now);
      if (away === null) return null;
      untold = untold === null ? away : Math.min(untold, away);
      return untold;
    },
    told() { untold = null; },
  };
}

export const hasNews = (found) => Boolean(found && (found.chats.length || found.tasks_total || found.unread));

const many = (count, one, more = `${one}s`) => `${count} ${count === 1 ? one : more}`;

export function awayText(ms) {
  const minutes = Math.max(1, Math.round(ms / 60_000));
  if (minutes < 60) return many(minutes, "minute");
  const hours = Math.round(minutes / 60);
  return hours < 48 ? many(hours, "hour") : many(Math.round(hours / 24), "day");
}

const MISSION = {
  finished: { tone: "good", text: "Mission finished" },
  gaps: { tone: "warn", text: "Mission ended with something missing" },
  stopped: { tone: "muted", text: "Mission stopped" },
};

/** What happened in one conversation, the most important first. */
export function chatLines(chat, nameOf) {
  const lines = chat.missions.map((mission) => {
    const { tone, text } = MISSION[mission.state] ?? MISSION.stopped;
    const gap = mission.state === "gaps" && mission.report?.gaps[0];
    return { tone, text: `${text}: ${mission.goal}${gap ? ` (${gap})` : ""}` };
  });
  if (chat.failed_total) lines.push({ tone: "bad", text: `${many(chat.failed_total, "command")} failed and not solved since: ${chat.failed[0]}` });
  if (chat.cut_off.length) lines.push({ tone: "bad", text: `Cut off partway, outcome unknown: ${chat.cut_off[0]}` });
  if (chat.errors) lines.push({ tone: "warn", text: `${many(chat.errors, "answer")} ended in an error` });
  if (chat.commands && !chat.failed_total && !chat.cut_off.length) lines.push({ tone: "good", text: `${many(chat.commands, "command")} ran, none left failing` });
  if (chat.replies) lines.push({ tone: "muted", text: `${many(chat.replies, "message")} from ${chat.by.slice(0, 3).map(nameOf).join(", ")}${chat.by.length > 3 ? ` and ${chat.by.length - 3} more` : ""}` });
  return lines;
}

/** The whole absence in one sentence. */
export function headline(found, waiting) {
  const all = found.chats;
  const count = (state) => all.reduce((sum, chat) => sum + chat.missions.filter((mission) => mission.state === state).length, 0);
  const failed = all.reduce((sum, chat) => sum + chat.failed_total + chat.cut_off.length, 0);
  const parts = [];
  if (count("finished")) parts.push(`${many(count("finished"), "mission")} finished`);
  if (count("gaps")) parts.push(`${many(count("gaps"), "mission")} ended with something missing`);
  if (failed) parts.push(`${many(failed, "command")} ${failed === 1 ? "needs" : "need"} a look`);
  if (found.tasks_total) parts.push(`${many(found.tasks_total, "task")} done`);
  if (waiting) parts.push(`${waiting} waiting for you`);
  if (!parts.length && all.length) parts.push(`${many(all.length + found.more, "conversation")} moved on`);
  if (found.unread) parts.push(`${many(found.unread, "conversation")} couldn't be read`);
  return parts.length ? `${parts.join(", ")}.` : "Nothing happened while you were away.";
}

// Aurelia refuses control characters, and text over its limits.
const plain = (text, most) => {
  const clean = [...String(text).replace(/[\u0000-\u001f\u007f]+/g, " ").trim()];
  return clean.length > most ? `${clean.slice(0, most - 1).join("")}…` : clean.join("");
};

/** The same briefing as an Aurelia storyline: told in order, one beat for each conversation. */
export function catchUpScene(found, waiting, nameOf) {
  const told = found.chats.filter((chat) => chatLines(chat, nameOf).length).slice(0, 8);
  const severity = (chat) => ({ bad: "critical", warn: "warning", good: "info", muted: "neutral" })[chatLines(chat, nameOf)[0].tone];
  const line = headline(found, waiting);
  const scene = {
    type: "SCENE_SPAWN", storyline_id: "while-you-were-away", title: "While you were away", hypothesis: plain(line, 240),
    briefing: {
      headline: plain(line, 160),
      beats: [
        { id: "all", say: plain(`You were away for ${awayText(found.until - found.since)}. ${line}`, 400) },
        ...told.map((chat, index) => ({
          id: `chat-${index + 1}`, window: "events", focus_key: `chat-${index + 1}`,
          say: plain(`${chat.title}: ${chatLines(chat, nameOf)[0].text}`, 400),
        })),
      ],
      sources: [{ label: "Consilium's saved records" }],
    },
  };
  if (told.length) {
    scene.windows = [{
      id: "events", component: "timeline", title: "While you were away",
      payload: {
        events: told.map((chat, index) => ({
          id: `chat-${index + 1}`, severity: severity(chat),
          ts: new Date(chat.latest).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }).replace(/\s/g, " "),
          label: plain(`${chat.title}: ${chatLines(chat, nameOf)[0].text}`, 160),
        })),
      },
    }];
  }
  return scene;
}
