import type { ConversationSyncStatus } from "./api";

export type ConversationSyncSnapshot = { statuses: Record<string, ConversationSyncStatus>; verified: boolean };
export function conversationSyncBadge(status: ConversationSyncStatus | undefined, verified?: boolean): {
  state: "synced" | "syncing" | "disconnected" | "unavailable";
  mark: string;
  label: string;
  reason: string;
} | null;
export function createConversationSyncReader(
  read: () => Promise<Record<string, ConversationSyncStatus>>,
  report: (snapshot: ConversationSyncSnapshot) => void,
): { refresh(): Promise<void>; invalidate(): Promise<void>; stop(): void };
