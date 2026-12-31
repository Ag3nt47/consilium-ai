import { api, type ChatEvent } from "../../api";
import { command } from "../backend";
import { capabilityRead } from "../capabilities";
import { openInParts } from "./pages.mjs";

/** The newest part of a conversation, or the part that ends where another began. In the demo a place is a count of messages. */
const readPart = command<{ id: string; before: number | null }, { events: ChatEvent[]; earlier: number | null }>("chat_pages_read", async ({ id, before }) => {
  const all = await api.load(id), end = before ?? all.length, start = Math.max(0, end - (before === null ? 240 : 2_000));
  return { events: all.slice(start, end), earlier: start > 0 ? start : null };
});

/** Opens a conversation, in parts while that is switched on. `rest` is only called for one opened in parts. */
export async function openConversation(id: string, { first, rest, wanted }: { first(events: ChatEvent[]): void; rest(events: ChatEvent[]): void; wanted(): boolean }) {
  if (await capabilityRead("paged_chats")) return openInParts<ChatEvent>({ readPart: (before) => readPart({ id, before }), readAll: () => api.load(id), first, rest, wanted });
  first(await api.load(id));
}
