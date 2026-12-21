export const DEFAULT_PHONETICS: Record<string, string>;
export function sanitizeForSpeech(text: string, phonetics?: Record<string, string>): string;
export function speechPriority(event: { kind: string; text: string; requests?: string[] }): number;
export function isNoise(text: string): boolean;
export function limitBriefing(text: string): string;
export function fallbackBriefing(messages: string[]): string;
