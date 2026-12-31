import { command } from "../backend";

export interface Checkpoint {
  commit: string; base: string; requirements: string[]; steps: string[]; changed: string[]; uncommitted: string[]; failures: string[]; cut_off: string[]; blockers: string[]; next: string; at: number;
}
export type JobState = "waiting" | "working" | "reviewing" | "needs_you" | "ready" | "merged" | "set_aside";
export interface Upkeep {
  on: boolean; now: string; next: string | null; project: string | null; spent: number; allowed: number;
  jobs: { id: string; title: string; state: JobState; conversation: string | null; checkpoint: Checkpoint | null }[];
}
export interface ClaimRow { project: string; file: string; folder: string; title: string; conversation: string; since: number; told: string[] }

const HOUR = 3_600_000;
// Invented, and the same every time.
export const upkeepView = command<object, Upkeep>("idle_maintenance_view", () => ({
  on: false, now: "", next: "Say how large an image may be before it is refused", project: "/projects/image-service", spent: 310_000, allowed: 2_000_000,
  jobs: [{
    id: "a", title: "Keep the cache under its limit when two uploads end at once", state: "working", conversation: null,
    checkpoint: {
      base: "8f2c1d7a40", commit: "c1d90be233", at: Date.now() - HOUR / 3, next: "Find out why `npm test -- cache` fails, and mend it.",
      requirements: ["The cache never holds more than its limit", "A test fails without the change"], steps: ["Count the bytes under the same lock as the write", "Add a test with two uploads at once"],
      changed: ["src/cache.ts", "tests/cache.test.ts"], uncommitted: ["src/cache.ts"], failures: ["npm test -- cache"], cut_off: [], blockers: [],
    },
  }, { id: "b", title: "Say how large an image may be before it is refused", state: "waiting", conversation: null, checkpoint: null }],
}));
export const claimsView = command<object, ClaimRow[]>("file_claims_view", () => [
  { project: "/projects/image-service", file: "src/cache.ts", folder: "/projects/night/a/image-service", title: "Night shift: Keep the cache under its limit", conversation: "a", since: Date.now() - 2 * HOUR, told: [] },
  { project: "/projects/image-service", file: "src/server.ts", folder: "/projects/image-service", title: "Caching strategy for the image service", conversation: "c", since: Date.now() - HOUR, told: ["/projects/night/a/image-service"] },
]);
