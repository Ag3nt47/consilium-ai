import type { AgentInfo } from "./api";
import type { Harness } from "./council-harnesses";

// Only custom harnesses store instructions. App details and tasks stay out of saved rows.
function savedRow(harness: Harness): Harness {
  const { id, kind, name, agent } = harness;
  return kind === "custom"
    ? { id, kind, name, agent, instructions: harness.instructions }
    : { id, kind, name, agent };
}

/** Only catalog entries participate. Keep other saved harnesses in their original positions. */
export function planHarnessAssignments(
  saved: Harness[], catalog: Harness[], pilots: AgentInfo[], agentId: string, replace: boolean,
): { next: Harness[]; added: number; assigned: number; replaced: number } {
  const next = saved.map(savedRow);
  const plan = { next, added: 0, assigned: 0, replaced: 0 };
  if (!agentId?.trim() || !pilots.some((pilot) => pilot.id === agentId)) return plan;

  const byId = new Map(next.map((row) => [row.id, row]));
  for (const harness of catalog) {
    const row = byId.get(harness.id);
    if (!row) {
      const added = savedRow(harness);
      added.agent = agentId;
      byId.set(added.id, added);
      next.push(added);
      plan.added++;
    } else if (row.agent !== agentId && (!row.agent || replace)) {
      if (row.agent) plan.replaced++;
      else plan.assigned++;
      row.agent = agentId;
    }
  }
  return plan;
}
