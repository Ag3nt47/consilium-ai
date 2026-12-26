export interface ActivityLine {
  key: string;
  name: string;
  nameColor: string;
  label: string;
  detail: string | undefined;
  percent: number | null;
  /** When it was reported, for telling simultaneous changes in order. */
  at: number | undefined;
  group: { label: string; color: string };
}
export interface FeedRow extends ActivityLine { id: number; text: string }
export interface Feed { rows: FeedRow[]; last: Record<string, string>; count: number }
export const FEED_LINES: number;
export const emptyFeed: Feed;
export function nextFeed(feed: Feed, lines: readonly ActivityLine[]): Feed;
export function isCurrent(feed: Feed, row: FeedRow): boolean;
