export function amount(value: number | null | undefined): string;
export function share(part: number, of: number): string;
export function seconds(ms: number | null | undefined): string;
export function saved(before: number | null | undefined, now: number | null | undefined): string;
export function tokensPerCorrect(row: { tokens: number | null; right: number }): number | null;
export const SKILLS: Record<string, string>;
export const KINDS: Record<string, string>;
export function typedNumber(text: string | null | undefined): number | null;
export function typedMoney(text: string | null | undefined): number | null;
