export type Card = { name: string; total_mb: number; free_mb: number | null; celsius: number | null; watts: number | null };
/** `cards` is null for a computer that keeps its graphics cards to itself. */
export type PoolComputer = { id: string; name: string; cards: Card[] | null };
export type PoolCard = { computer: string; computerName: string; index: number; card: string; usable: number };
export type PoolPart = PoolCard & { share: number };
export const CARD_RESERVE: number;
export function usableCards(computers: readonly PoolComputer[]): PoolCard[];
export function poolFit(computers: readonly PoolComputer[], weightsMb: number): {
  kind: "ask" | "card" | "computer" | "split" | "none"; total: number; unknown: string[]; missing?: number; parts: PoolPart[];
};
