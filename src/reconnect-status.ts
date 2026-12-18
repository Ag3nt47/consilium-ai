import type { ReconnectSyncStatus } from "./api";

const RECONNECT_NOTICE_QUIET_MS = 60_000;

/** A flapping link can retry freely without announcing every new transport session. */
export function shouldAnnounceReconnect(lastSeen: Map<string, number>, node: string, now: number): boolean {
  const previous = lastSeen.get(node);
  lastSeen.set(node, now);
  return previous === undefined || now - previous >= RECONNECT_NOTICE_QUIET_MS;
}

export function expireReconnectStatus(
  current: Record<string, ReconnectSyncStatus>,
  expired: ReconnectSyncStatus,
): Record<string, ReconnectSyncStatus> {
  if (current[expired.node] !== expired) return current;
  const next = { ...current };
  delete next[expired.node];
  return next;
}
