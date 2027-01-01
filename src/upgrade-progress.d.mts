export function parseUpgradeFollowUps(ledger: string): Array<{ title: string; status: string }>;
export function parseUpgradeProgress(ledger: string): Array<{
  number: string;
  title: string;
  done: number;
  total: number;
  active: number;
  excluded: number;
  remaining: Array<{ title: string; status: string }>;
  percentage: number;
  activePercentage: number;
}>;
type UpgradeDocument = ReturnType<typeof parseUpgradeProgress>[number];
export function upgradeTaskTitle(number: string, title: string): string | null;
export function upgradeQueue<T extends { title: string }>(doc: UpgradeDocument, board: T[]): Array<{
  title: string; status: string; key: string | null; task: T | undefined;
}>;
export function upgradeTotals(documents: UpgradeDocument[]): {
  total: number; verified: number; partial: number; building: number; next: number; later: number;
};
export function parseUpgradeReviews(ledger: string): UpgradeDocument[];
