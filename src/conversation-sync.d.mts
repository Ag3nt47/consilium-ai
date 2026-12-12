import type { ConversationSyncStatus } from "./api";

/** Client-only evidence marker when a response omitted a previously shared conversation. */
export type ConversationSyncEvidence = ConversationSyncStatus & { verified?: boolean };
export type ConversationSyncSnapshot = { statuses: Record<string, ConversationSyncEvidence>; verified: boolean };
export function conversationSyncBadge(status: ConversationSyncEvidence | undefined, verified?: boolean): {
  state: "synced" | "syncing" | "disconnected" | "unavailable";
  mark: string;
  label: string;
  reason: string;
} | null;
export function createConversationSyncReader(
  read: () => Promise<Record<string, ConversationSyncStatus>>,
  report: (snapshot: ConversationSyncSnapshot) => void,
): { refresh(): Promise<void>; invalidate(): Promise<void>; stop(): void };
