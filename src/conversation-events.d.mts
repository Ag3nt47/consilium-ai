import type { ChatEvent } from "./api";
export function orderConversationEvents(events: ChatEvent[]): ChatEvent[];
export function mergeConversationEvent(events: ChatEvent[], event: ChatEvent): ChatEvent[];
