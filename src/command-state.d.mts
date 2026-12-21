export type CommandState = "ran" | "denied" | "unknown";
export const UNKNOWN_OUTCOME: string;
export function unknownOutcomeNote(eventId: string, index: number): string;
type CommandEvent = { id?: string; sender: string; kind: string; text: string; via?: string | null; source_event?: string | null };
export function handledCommands(events: readonly CommandEvent[], peerCommandQuote?: (event: CommandEvent, index: number) => string | null): Map<string, CommandState>;
