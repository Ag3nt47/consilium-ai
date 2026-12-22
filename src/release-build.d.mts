export interface ReleaseRun {
  id?: number;
  event?: string;
  status?: string;
  conclusion?: string | null;
  created_at?: string;
  run_started_at?: string;
  updated_at?: string;
}
export interface ReleaseStep { name?: string; status?: string; conclusion?: string | null }
export interface ReleaseJob { name?: string; status?: string; conclusion?: string | null; steps?: ReleaseStep[] }
export interface BuildProgress { percent: number; stage: "building" | "publishing" | "failed"; label: string }
export const DEFAULT_BUILD_MS: number;
export const MIN_REAL_BUILD_MS: number;
export const WEIGHTS: { prepare: number; builds: number; publish: number };
export const ACTIVE_CAP: number;
export function activeReleaseRun(runs: ReleaseRun[] | null | undefined): ReleaseRun | null;
export function typicalBuildMs(runs: ReleaseRun[] | null | undefined): number;
export function jobFraction(job: ReleaseJob | null | undefined): number;
export function installerJobs(jobs: ReleaseJob[] | null | undefined): { total: number; done: number; failed: boolean; builds: ReleaseJob[] } | null;
export function buildTimeLeftMs(run: ReleaseRun | null | undefined, typicalMs?: number, now?: number): number | null;
export function buildProgress(run: ReleaseRun | null, jobs: ReleaseJob[] | null | undefined, typicalMs?: number, now?: number): BuildProgress | null;
