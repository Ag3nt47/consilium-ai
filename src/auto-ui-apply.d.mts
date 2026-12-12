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
  attachments: number;
  capturing: boolean;
  idleMs: number;
}): boolean;
export function saveResume(
  storage: Pick<Storage, "setItem">,
  point: { conversation: string | null; draft: string; version: string | null },
  now?: number,
): boolean;
export function peekResume(storage: Pick<Storage, "getItem">, now?: number): ResumePoint | null;
export function clearResume(storage: Pick<Storage, "removeItem">): void;
export function mayReload(state: { saved: boolean; draft: string; automatic: boolean }): "yes" | "no" | "ask";
