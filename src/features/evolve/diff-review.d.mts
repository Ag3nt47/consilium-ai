export interface ReviewDiff { patch: string; cut: boolean }
export function diffProblem(diff: ReviewDiff): string;
export function requestReviewedMerge(reviewed: ReviewDiff, read: () => Promise<ReviewDiff>, request: () => Promise<unknown>): Promise<unknown>;
