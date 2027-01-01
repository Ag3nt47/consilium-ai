import type { LinkStatus, LinkPeer } from "./api";

export type DeviceFilter = "all" | "online" | "offline" | "queued";
export type LinkChange = { time: number; device: string; message: string };
export function deviceMatches(peer: LinkPeer, filter: DeviceFilter, search: string): boolean;
export function linkSummary(status: LinkStatus): {
  online: number; outgoing: number; incoming: number; delayed: boolean;
};
export function updateLinkHistory(history: LinkChange[], before: LinkStatus | null,
  after: LinkStatus, time: number): LinkChange[];
