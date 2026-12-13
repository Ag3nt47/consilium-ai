import type { ChatEvent } from "./api";
export function mergeConversationEvent(events: ChatEvent[], event: ChatEvent): ChatEvent[];
export function mergeConversationEvents(events: ChatEvent[], incoming: ChatEvent[]): ChatEvent[];
export function markDeleted(id: string): void;
