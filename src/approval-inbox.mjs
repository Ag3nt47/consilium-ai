// What the approval inbox shows for one list of waiting items (src-tauri/src/approvals.rs).

import { isLocalMcpRequest, isMcpCall } from "./mcp.mjs";

const KINDS = { request: "Request", command: "Command", tool: "Tool call", control: "Window control" };

export const kindName = (kind) => KINDS[kind] ?? "Request";

/** The same name for an item in every refresh, so an answer in progress stays with its row. */
export const itemKey = (conversation, item) => `${conversation}/${item.kind}/${item.event}/${item.index}`;

/** Reuse the desktop inbox snapshot. A code fence alone never makes a tool eligible. */
export function trayTools(waiting, conversation) {
  if (!conversation || !waiting) return null;
  const groups = waiting.groups.filter((group) => group.conversation === conversation);
  if (groups.length !== 1) return null;
  const [group] = groups;
  const tools = new Map();
  for (const item of group.items) {
    if (item.kind !== "tool" || item.linked !== false || !item.label || !item.text) continue;
    const key = `${item.event}#${item.index}`;
    if (tools.has(key)) return null;
    tools.set(key, { group, item });
  }
  return tools.size ? tools : null;
}

/** The chat and the approval list can refresh in either order. */
export function trayToolMatch(tools, event, index, fence) {
  const review = tools.get(`${event.id}#${index}`);
  if (!review || !isMcpCall(fence) || !isLocalMcpRequest(event)) return null;
  return event.conversation === review.group.conversation && event.sender === review.item.sender
    && event.ts === review.item.ts ? review : null;
}

/** One line for the head of the panel. */
export function inboxSummary(waiting) {
  if (!waiting) return "Reading your conversations…";
  const chats = waiting.conversations ?? waiting.groups.length;
  const shown = waiting.groups.reduce((sum, group) => sum + group.items.length, 0);
  const parts = [];
  if (waiting.total === 0) parts.push("Nothing is waiting for you.");
  else {
    parts.push(`${waiting.total} waiting in ${chats} ${chats === 1 ? "conversation" : "conversations"}`);
    if (shown < waiting.total) parts.push(`the ${shown} that have waited longest are shown`);
  }
  if (waiting.unread) parts.push(`${waiting.unread} ${waiting.unread === 1 ? "conversation" : "conversations"} couldn't be read`);
  return parts.join(" · ");
}

export function waitedFor(ts, now) {
  const minutes = Math.max(0, Math.floor((now - ts) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h`;
}

/**
 * Who hears the answer to a request in another chat: the AI that asked, if it is a member here.
 * Otherwise every member, or the other computer when there is none, as in the chat's own card.
 */
export function answerTargets(item, memberIds) {
  const direct = !item.linked && memberIds.includes(item.sender);
  return { to: direct ? [item.sender] : [...memberIds], useLocalFallback: !direct && memberIds.length === 0 };
}

/** The number on the button; nothing at zero. */
export const badge = (total) => (total > 99 ? "99+" : total > 0 ? String(total) : "");
