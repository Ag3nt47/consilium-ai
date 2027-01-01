import { command } from "../backend";

export interface Item { kind: "copy" | "branch"; name: string; project: string; at: string; proof: string; bytes: number }
export interface Found { stale: Item[]; kept: { name: string; why: string }[] }

// Invented, and the same every time.
const demo: Found = {
  stale: [
    { kind: "copy", name: "evolve-3f0c91ab", project: "", at: "4c1f", proof: "Everything in it is on a branch of /projects/image-service.", bytes: 412_000_000 },
    { kind: "branch", name: "consilium/night-7be2d010", project: "/projects/image-service", at: "9ae0", proof: "All its commits are in “main”.", bytes: 0 },
  ],
  kept: [
    { name: "9d27aa04", why: "It holds changes that were never committed." },
    { name: "consilium/update-1c55e8f2", why: "It belongs to “GitHub's checks fail: test (ubuntu-latest)”." },
  ],
};
export const markOf = (item: Item) => JSON.stringify([item.kind, item.project, item.name, item.at]);
export const lookForStale = command<object, Found>("stale_files_look", () => demo);
export const askToClear = command<{ conversation: string; chosen: string[] }, string>("stale_files_ask", () => "demo");
