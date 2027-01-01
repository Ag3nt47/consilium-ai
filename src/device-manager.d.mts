import type { LinkStatus, LinkPeer } from "./api";

export type DeviceFilter = "all" | "online" | "offline" | "queued";
export function syncDelayed(status: LinkStatus): boolean;
export function deviceMatches(peer: LinkPeer, filter: DeviceFilter, search: string): boolean;
export function linkSummary(status: LinkStatus): {
  online: number; outgoing: number; incoming: number; delayed: boolean;
};
