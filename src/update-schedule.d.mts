export interface ScheduleCache { lastCheck?: number; expected?: string; expectedSince?: number }
export const NORMAL_INTERVAL_MS: number;
export const EXPECTED_INTERVAL_MS: number;
export const EXPECTED_WINDOW_MS: number;
export function updateExpected(cache: ScheduleCache | null | undefined, now?: number): boolean;
export function checkInterval(cache: ScheduleCache | null | undefined, now?: number): number;
export function nextCheckDelay(cache: ScheduleCache | null | undefined, now?: number): number;
export function recordExpected(cache: ScheduleCache | null | undefined, version: string | undefined, now?: number): { expected?: string; expectedSince?: number };
