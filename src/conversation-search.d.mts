export interface SearchHit { event: string; sender: string; ts: number; snippet: string }
export interface SearchGroup {
  conversation: string;
  title: string;
  updated: number;
  title_match: boolean;
  total: number;
  hits: SearchHit[];
}
export interface SearchOutcome { groups: SearchGroup[]; messages: number; partial: boolean }
export interface SearchRow { kind: "conversation" | "message"; conversation: string; event: string | null }

export const MIN_QUERY: number;
export function fold(text: string): string;
export function searchTerms(query: string): string[];
export function highlightParts(text: string, terms: string[]): { text: string; hit: boolean }[];
export function searchLoaded(
  conversations: { id: string; title: string; updated: number }[],
  eventsOf: (id: string) => { id: string; sender: string; ts: number; kind: string; text: string }[],
  query: string,
): SearchOutcome;
export function flatResults(outcome: SearchOutcome | null): SearchRow[];
export function searchSummary(outcome: SearchOutcome | null): string;
export function messageElementId(eventId: string): string;
