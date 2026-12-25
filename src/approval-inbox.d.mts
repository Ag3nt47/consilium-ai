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
export interface WaitingApprovals { groups: WaitingGroup[]; total: number; unread: number }
export function kindName(kind: WaitingKind): string;
export function itemKey(conversation: string, item: WaitingItem): string;
export function inboxSummary(waiting: WaitingApprovals | null): string;
export function waitedFor(ts: number, now: number): string;
export function answerTargets(item: WaitingItem, memberIds: readonly string[]): { to: string[]; useLocalFallback: boolean };
export function badge(total: number): string;
