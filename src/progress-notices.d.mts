export interface ProgressNotice {
  id: string;
  label: string;
  /** Who or what reported it: an AI's name, "GitHub", and so on. */
  source: string;
  /** 0 to 100, or null when not known. */
  percent: number | null;
  /** When it is expected to end (ms since the epoch), or null. */
  endsAt: number | null;
  state: "running" | "done" | "failed";
  detail: string;
  startedAt: number;
  updatedAt: number;
  firstPercent: { percent: number; at: number } | null;
  /** A page that shows more, opened when the notice is clicked. */
  href?: string;
}

export interface PostedNotice {
  id: string;
  label: string;
  source?: string;
  percent?: number | null;
  /** Time left from now, in milliseconds. */
  leftMs?: number | null;
  state?: ProgressNotice["state"];
  detail?: string;
  startedAt?: number;
  href?: string;
}

export interface NoticeBoard {
  post(notice: PostedNotice): void;
  clear(id: string): void;
  snapshot(): ProgressNotice[];
  subscribe(listener: () => void): () => void;
}

export const STALE_MS: number;
export const FINISHED_LINGER_MS: number;
export const MAX_SHOWN: number;
export function parseDuration(text: string): number | null;
export function parseProgressLine(line: string): {
  label: string; percent: number | null; leftMs: number | null; state: ProgressNotice["state"]; detail: string;
} | null;
export function noticesFromMessages(
  events: readonly { sender: string; kind: string; text: string; ts: number }[],
  nameOf?: (sender: string) => string,
): ProgressNotice[];
export function noticesFromActivity(
  activities: readonly {
    conversation: string; agent: string; label: string; started_at: number; updated_at: number;
    progress?: { completed: number; total: number; current_task?: string };
  }[],
  nameOf?: (agent: string) => string,
): ProgressNotice[];
export function noticeView(notice: ProgressNotice, now: number): { percent: number | null; leftMs: number | null; overdue: boolean };
export function formatLeft(leftMs: number | null): string;
export function visibleNotices(notices: readonly ProgressNotice[], now: number, dismissed?: ReadonlySet<string>): ProgressNotice[];
export function createNoticeBoard(clock?: () => number): NoticeBoard;
export const noticeBoard: NoticeBoard;
