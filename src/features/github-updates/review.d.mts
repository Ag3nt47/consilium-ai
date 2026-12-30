import type { Decision, Item } from "./api";
export function decision(item: Item, action: Decision["action"]): Decision | null;
export function skillPatch(before: string, after: string): string;
