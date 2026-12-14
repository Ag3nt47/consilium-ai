// Color codes for the Explainability box: each kind of AI activity gets one fixed color, so a
// glance tells whether an AI is thinking, reading, changing files, running commands or waiting.

/** Ordered legend. `kinds` are the activity kinds the engine reports (AgentActivity.kind). */
export const ACTIVITY_COLOR_GROUPS = [
  { id: "starting", label: "Starting", color: "#94a3b8", kinds: ["preparing"] },
  { id: "thinking", label: "Thinking / planning", color: "#a78bfa", kinds: ["thinking", "planning"] },
  { id: "reading", label: "Reading / researching", color: "#38bdf8", kinds: ["reading", "researching", "tool"] },
  { id: "editing", label: "Changing files", color: "#34d399", kinds: ["coding"] },
  { id: "running", label: "Running commands", color: "#fbbf24", kinds: ["running"] },
  { id: "handoff", label: "Delegating / reporting", color: "#f472b6", kinds: ["delegating", "reporting"] },
  { id: "waiting", label: "Waiting", color: "#fb923c", kinds: ["waiting"] },
  { id: "working", label: "Working", color: "#9ca3af", kinds: ["working"] },
];

const BY_KIND = new Map(ACTIVITY_COLOR_GROUPS.flatMap((g) => g.kinds.map((k) => [k, g])));
const FALLBACK = ACTIVITY_COLOR_GROUPS[ACTIVITY_COLOR_GROUPS.length - 1];

/** Color group for an activity kind and label; unknown kinds fall back to "Working". */
export function activityColorGroup(kind, label = "") {
  const k = String(kind || "").toLowerCase();
  if (BY_KIND.has(k)) return BY_KIND.get(k);
  if (/^waiting\b/i.test(String(label))) return BY_KIND.get("waiting");
  return FALLBACK;
}

/** One-line legend for the box's tooltip. */
export function activityLegendText() {
  return ACTIVITY_COLOR_GROUPS.map((g) => g.label).join(" · ");
}
