import type { WaitingApprovals, WaitingItem } from "./approval-inbox.mjs";
import type { NightJob, NightShift } from "./night-shift.mjs";

export type Changes = { patch: string; cut: boolean };
export function commandIsCurrent(waiting: WaitingApprovals | null, conversation: string, item: WaitingItem): boolean;
export function toolIsCurrent(waiting: WaitingApprovals | null, conversation: string, item: WaitingItem): boolean;
export function jobIsCurrent(view: NightShift | null, job: NightJob): boolean;
export function patchIsComplete(changes: Changes | null): changes is Changes;
export function verifyMerge(job: NightJob, changes: Changes,
  readJobList: () => Promise<NightShift>, readPatch: (job: string) => Promise<Changes>): Promise<boolean>;
