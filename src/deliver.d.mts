export type Delivered<T> = { ok: true; value: T } | { ok: false; error: unknown };
export interface DeliverOptions {
  key?: string;
  back?: () => void;
  failed?: (reason: string) => string;
}
export interface Deliver {
  <T>(work: () => T | Promise<T>, options?: DeliverOptions): Promise<Delivered<T>>;
  once<T>(key: string, work: () => T | Promise<T>): Promise<T>;
  sending(): boolean;
}
export function createDeliver(showError: (message: string) => void): Deliver;
export function putBack(now: string, unsent: string): string;
export function addBelow(now: string, text: string): string;
