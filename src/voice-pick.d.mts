export type VoiceLike = { name: string; localService: boolean };
export const PREFERRED: Record<string, string[]>;
export function voiceQuality(name: string): number;
export function voiceBaseName(name: string): string;
export function pickVoice<V extends VoiceLike>(agent: string, voices: V[], chosen?: string, localOnly?: boolean): V | null;
