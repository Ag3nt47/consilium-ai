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
