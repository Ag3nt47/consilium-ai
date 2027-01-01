import type { LinkPeer, LinkStatus } from "./api";
export type LinkChange = {
  time: number; node?: string; name?: string; message: string;
  transition?: "connected" | "disconnected" | "paired" | "removed";
  route?: string;
};
export function findDevices(peers: LinkPeer[], query: string, filter: string): LinkPeer[];
export function syncDelayed(status: LinkStatus): boolean;
export function deviceRoute(peer: LinkPeer): string;
export function linkHistory(history: LinkChange[], before: LinkStatus | null, after: LinkStatus, time: number): LinkChange[];
