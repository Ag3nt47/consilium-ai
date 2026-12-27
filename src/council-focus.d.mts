export const COUNCIL_FOCUS_IDLE_MS: number;
export const COUNCIL_FOCUS_LEAVE_MS: number;

/** The id of the top-most working AI, otherwise of the top-most AI that can still answer. */
export function councilFocus(members: readonly { id: string; working: boolean; resting: boolean }[]): string | null;

export function councilRestTop(
  list: Pick<HTMLElement, "scrollTop" | "scrollHeight" | "clientHeight" | "getBoundingClientRect">,
  card: Pick<HTMLElement, "getBoundingClientRect">,
  inset?: number,
): number;

/** Keeps the council list resting on one card without scrolling under the person's pointer. */
export function followCouncilFocus(list: HTMLElement): {
  rest(id: string | null, glide: boolean): void;
  stop(): void;
};
