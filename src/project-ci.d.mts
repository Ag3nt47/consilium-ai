import type { CiStatus } from "./projects";
export declare function ciDotTitle(s: CiStatus): string;
export declare const CI_DOT_TTL: number;
export declare function makeCiDots(
  fetcher: (paths: string[]) => Promise<CiStatus[]>,
  now?: () => number,
): (paths: string[]) => Promise<Map<string, CiStatus>>;
