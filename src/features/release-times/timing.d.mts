export interface GitHubJob { name: string; result: string | null; runner: string; asked: string | null; began: string | null; ended: string | null; steps?: { name: string; began: string | null; ended: string | null }[] }
export interface GitHubRun { id: number; sha: string; attempt: number; created: string; ended: string; jobs: GitHubJob[] }
export interface Release { version: string; published: string | null; sha: string }
export interface Update {
  version: string; from: string; os: string; began: number | null; loaded: number | null; staged: number | null; installing: number | null; running: number | null; bytes: number | null; failed: boolean;
}
export interface Build { platform: string; runner: string; ended: number | null; queue: number | null; took: number | null; bundle: number | null; cacheLoad: number | null; cacheSave: number | null; cache: "reused" | "rebuilt" | "unknown"; packages: number | null }
export interface InstallerChecks { appleCheck: number | null; intelCheck: number | null; intelWait: number | null; intelJob: number | null; afterBuilds: number | null }
export interface ReleaseRun { checks: InstallerChecks | null; id: number; version: string | null; attempt: number; published: number | null; waited: number | null; builds: Build[]; build: number | null; total: number | null; slowest: string | null; heldUp: number | null }
export interface PlatformRow { key: string; platform: string; runner: string; count: number; queue: number | null; took: number | null; bundle: number | null; reused: number | null; reusedCount: number; rebuilt: number | null; rebuiltCount: number }
export interface UpdateRow { version: string; from: string; os: string; failed: boolean; bytes: number | null; began: number | null; noticed: number | null; load: number | null; stage: number | null; waited: number | null; restart: number | null; total: number | null }
export function between(from: number | null, to: number | null): number | null;
export function middle(values: readonly (number | null)[]): number | null;
export function duration(seconds: number | null | undefined): string;
export function releaseRun(run: GitHubRun, releases?: readonly Release[]): ReleaseRun;
export function byPlatform(runs: readonly ReleaseRun[]): PlatformRow[];
export function findings(runs: readonly ReleaseRun[]): string[];
export function updateRow(update: Update, releases?: readonly Release[]): UpdateRow;
export function latestStagedInstaller(updates: readonly Update[]): { version: string; bytes: number; loaded: number } | null;
