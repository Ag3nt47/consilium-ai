export type ParticipantRef = { id: string; name: string };

export type InlineToken =
  | { type: "text"; text: string }
  | { type: "code"; text: string }
  | { type: "mention"; text: string; id: string; computer: string | null; color: string };

export type ParsedTaskLine = {
  kind: string;
  badge: string;
  verb: string;
  arg: string;
};

export type ParsedDirectiveLine = {
  kind: "withdraw" | "remember" | "title";
  label: string;
  arg: string;
};

export type ParsedTasksNote = {
  actor: { name: string; color: string | null } | null;
  clauses: {
    kind: string;
    badge: string;
    text: string;
    target?: { name: string; color: string | null };
  }[];
  progress: { raw: string; parts: { kind: string; text: string }[] } | null;
};

export type TaskClaim = {
  agent: string;
  action: string;
  task: string;
};

export function resolveMention(
  rawToken: string,
  agents?: readonly ParticipantRef[],
): { id: string; computer: string | null } | null;

export function participantColor(idOrHandle: string, agents?: readonly ParticipantRef[]): string;

export function resolveActorColor(displayName: string, agents?: readonly ParticipantRef[]): string | null;

export function tokenizeInline(text: string, agents?: readonly ParticipantRef[]): InlineToken[];
export function tokenizeStyled(text: string, agents?: readonly ParticipantRef[]): (InlineToken & { bold: boolean; at: number })[];

export function parseTaskLine(line: string): ParsedTaskLine | null;

export function parseDirectiveLine(line: string): ParsedDirectiveLine | null;

export function parseTasksNote(text: string, agents?: readonly ParticipantRef[]): ParsedTasksNote | null;

export function extractTaskClaims(text: string, defaultAgent: string, agents?: readonly ParticipantRef[]): TaskClaim[];
