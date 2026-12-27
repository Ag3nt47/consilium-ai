import type { AgentDraft, TurnState } from "./api";
export type Drafts = Readonly<Record<string, string>>;
export type DraftPart =
  | { kind: "text"; text: string }
  | { kind: "code"; text: string; lang: string }
  | { kind: "drawn"; text: string; closed: boolean };
export function withDraft(drafts: Drafts, conversation: string, draft: AgentDraft): Drafts;
export function withoutDraft(drafts: Drafts, agent: string): Drafts;
export function draftsOfTurn(drafts: Drafts, turn: TurnState): Drafts;
export function draftParts(text: string): DraftPart[];
