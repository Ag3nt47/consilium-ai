// Every feature, found by its folder. It is apart from registry.ts because each feature.tsx reads
// that file while this one is still collecting them.
import type { Feature } from "./registry";

let found: Record<string, { default: Feature }> = {};
try {
  found = import.meta.glob<{ default: Feature }>("./*/feature.tsx", { eager: true });
} catch {
  found = {}; // Read without Vite, as a Node test does, there is nothing to find.
}

export const FEATURES: readonly Feature[] = Object.values(found).map((module) => module.default)
  .sort((a, b) => (a.order ?? 500) - (b.order ?? 500) || a.id.localeCompare(b.id));
