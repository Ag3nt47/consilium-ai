import type { AgentActivity, ChatEvent, LinkedAiSwitchState, LinkPeer, TurnState } from "./api";

export interface ProgressEntry {
  id: string;
  activity: AgentActivity | undefined;
  task: string;
  percent: number | null;
  completed: number | null;
  total: number | null;
}

export function getProgressEntries(conversation: string | null, turn: TurnState | null, activities: Record<string, AgentActivity>): ProgressEntry[];
export function getPeerProgressEntries(conversation: string | null, peers: LinkPeer[]): (ProgressEntry & { node: string; computer: string })[];
export function mergeActivitySnapshot(conversation: string, previous: Record<string, AgentActivity>, snapshot: AgentActivity[]): Record<string, AgentActivity>;

export function observedLinkedAgents(events: ChatEvent[]): { node: string; agent: string }[];
export function getLinkedCouncilEntries(conversation: string | null, peers: LinkPeer[], observed: { node: string; agent: string }[], states: LinkedAiSwitchState[]): { node: string; agent: string; computer: string }[];
