export type CommandState = "ran" | "denied" | "unknown";
export const UNKNOWN_OUTCOME: string;
export function unknownOutcomeNote(eventId: string, index: number): string;
export function handledCommands(events: readonly { sender: string; kind: string; text: string }[]): Map<string, CommandState>;
