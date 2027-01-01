import type { api } from "./api";
import type { ActionEvent, Widget, WidgetAuthor } from "./genui.mjs";

export type ReplyClient = Pick<typeof api, "getCouncil" | "switchedOff" | "linkStatus" | "linkedAiSwitches" | "load">;
export function replyRecipient(
  client: ReplyClient, conversation: string, author: Omit<WidgetAuthor, "version">, ready: string[],
): Promise<NonNullable<ActionEvent["recipient"]> | null>;
export function widgetReply(
  client: ReplyClient,
  conversation: string, widget: Widget, action: ActionEvent, author: WidgetAuthor | undefined, ready: string[],
): Promise<{ action: ActionEvent; to: string[] }>;
