import type { Council, api } from "../../api";
export type AutomationScope = "chat" | "commands" | "continue";
export interface ChatPolicy { on: boolean; full_capacity: boolean }
export function policies(conversation: string | null, chat: ChatPolicy | null, council: Council | null): {
  id: AutomationScope; title: string; on: boolean | null; note: string;
}[];
export function turnOff(client: Pick<typeof api, "setChatAutoRun" | "setAutoRunCommands" | "setAutoContinue">, scope: AutomationScope, conversation: string, current: () => string | null): Promise<void>;
export function preserveSettings(fetched: Council, current: Council | null, started: number, latest: number): Council;
export function keepWatching(enabled: boolean, localCount: number, snapshot: { conversation: string; keys: Set<string> } | null, conversation: string | null): boolean;
