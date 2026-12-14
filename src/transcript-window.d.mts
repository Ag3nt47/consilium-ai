export const TRANSCRIPT_WINDOW: number;
export const TRANSCRIPT_STEP: number;
export const TRANSCRIPT_SLACK: number;
export function initialStart(length: number, size?: number): number;
export function advanceStart(start: number, length: number, following: boolean, size?: number, slack?: number): number;
export function earlierStart(start: number, step?: number): number;
export function startForIndex(start: number, index: number, lead?: number): number;
