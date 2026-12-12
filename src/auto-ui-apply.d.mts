export const IDLE_MS: number;
export const RESUME_MAX_AGE_MS: number;
export const RESUME_KEY: string;
export type ResumePoint = { conversation: string | null; draft: string; version: string | null };
export function readyToApply(state: {
  enabled: boolean;
  staged: boolean;
  updating: boolean;
  dialogOpen: boolean;
  editingOther: boolean;
  reading: boolean;
  idleMs: number;
}): boolean;
export function saveResume(
  storage: Pick<Storage, "setItem">,
  point: { conversation: string | null; draft: string; version: string | null },
  now?: number,
): boolean;
export function takeResume(storage: Pick<Storage, "getItem" | "removeItem">, now?: number): ResumePoint | null;
