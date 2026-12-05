export interface ScheduleCache { lastCheck?: number; expected?: string; expectedSince?: number }
export const NORMAL_INTERVAL_MS: number;
export const EXPECTED_INTERVAL_MS: number;
export function updateExpected(cache: ScheduleCache | null | undefined): boolean;
export function checkInterval(cache: ScheduleCache | null | undefined): number;
export function nextCheckDelay(cache: ScheduleCache | null | undefined, now?: number): number;
export function recordExpected(version: string | undefined): { expected?: string; expectedSince?: undefined };
