export type CommandState = "ran" | "denied" | "unknown";
export const UNKNOWN_OUTCOME: string;
export function unknownOutcomeNote(eventId: string, index: number): string;
export function handledCommands(events: readonly { id?: string; sender: string; kind: string; text: string; via?: string | null; source_event?: string | null }[]): Map<string, CommandState>;
