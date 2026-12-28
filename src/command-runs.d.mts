export type ManualRun = { conversation: string; key: string };
export function manualKeys(runs: readonly ManualRun[], conversation: string | null): Set<string>;
export function runTracked<T>(
  update: (change: (runs: ManualRun[]) => ManualRun[]) => void,
  conversation: string,
  key: string,
  submit: () => Promise<T>,
): Promise<T>;
export function pollCommandKeys(
  conversation: string,
  read: (conversation: string) => Promise<string[]>,
  accept: (keys: string[]) => void,
  interval: number,
): () => void;

export function followCommandProgress(
  conversation: string,
  handlers: {
    subscribe(receive: (keys: Iterable<string>) => void): () => void;
    post(id: string, key: string, first: boolean): void;
    tryFinish(id: string, key: string, waitedMs: number): boolean;
    remove(id: string): void;
  },
): () => void;
