export type WaitingKind = "request" | "command" | "tool" | "control";
export interface WaitingItem {
  kind: WaitingKind;
  event: string;
  index: number;
  sender: string;
  ts: number;
  text: string;
  label: string;
  risk: string | null;
  linked: boolean;
}
export interface WaitingGroup { conversation: string; title: string; auto_run: boolean; items: WaitingItem[] }
export interface WaitingApprovals { groups: WaitingGroup[]; total: number; conversations?: number; tool_calls?: number; unread: number }
export interface InboxReview { group: WaitingGroup; item: WaitingItem }
export function trayTools(waiting: WaitingApprovals | null, conversation: string | null): Map<string, InboxReview> | null;
export function trayToolMatch(tools: Map<string, InboxReview>, event: import("./api").ChatEvent, index: number,
  fence: import("./commands").Fence): InboxReview | null;
export function kindName(kind: WaitingKind): string;
export function itemKey(conversation: string, item: WaitingItem): string;
export function inboxSummary(waiting: WaitingApprovals | null): string;
export function waitedFor(ts: number, now: number): string;
export function answerTargets(item: WaitingItem, memberIds: readonly string[]): { to: string[]; useLocalFallback: boolean };
export function badge(total: number): string;
