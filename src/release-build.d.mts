export interface ReleaseRun {
  id?: number;
  event?: string;
  status?: string;
  conclusion?: string | null;
  created_at?: string;
  run_started_at?: string;
  updated_at?: string;
}
export interface ReleaseJob { name?: string; status?: string; conclusion?: string | null }
export interface BuildProgress { percent: number; stage: "building" | "publishing"; label: string }
export const DEFAULT_BUILD_MS: number;
export const MIN_REAL_BUILD_MS: number;
export const BUILDING_CAP: number;
export const PUBLISHING_PERCENT: number;
export function activeReleaseRun(runs: ReleaseRun[] | null | undefined): ReleaseRun | null;
export function typicalBuildMs(runs: ReleaseRun[] | null | undefined): number;
export function installerJobs(jobs: ReleaseJob[] | null | undefined): { total: number; done: number; failed: boolean } | null;
export function buildProgress(run: ReleaseRun | null, jobs: ReleaseJob[] | null | undefined, typicalMs?: number, now?: number): BuildProgress | null;
