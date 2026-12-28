/**
 * Universal adapter for connecting and running any configured cloud or local AI
 * across all Council harnesses and Red Team AI harnesses.
 */

function toIdSet(value) {
  if (!value) return new Set();
  return value instanceof Set ? value : new Set(value);
}

function agentRank(agent) {
  if (!agent.local_model && agent.member) return 0;
  if (agent.local_model && agent.member && !agent.red_team) return 1;
  if (!agent.local_model && !agent.member) return 2;
  if (agent.local_model && !agent.member && !agent.red_team) return 3;
  return 4;
}

/**
 * Return all cloud and local AIs eligible to connect to and run harnesses and Red Team AI harnesses.
 * Includes Council members, non-member configured AIs, Red Team/Blue Team local models, and
 * switched-off local models (which are auto-connected and powered on when run).
 */
export function eligibleHarnessAgents(agents, { exhaustedIds, offHereIds } = {}) {
  const exhausted = toIdSet(exhaustedIds);
  const offHere = toIdSet(offHereIds);
  return [...(agents ?? [])]
    .filter((agent) => {
      if (!agent?.id || exhausted.has(agent.id) || offHere.has(agent.id)) return false;
      if (agent.local_model) return true;
      return Boolean(agent.available);
    })
    .sort((left, right) => agentRank(left) - agentRank(right));
}

/**
 * Connect a cloud or local AI (`agentId`) as the pilot for every harness in `targets`,
 * returning a new saved-harnesses array with existing non-target harnesses preserved.
 */
export function connectAgentToHarnesses(saved, targets, agentId) {
  const byId = new Map();
  for (const item of saved ?? []) {
    if (item?.id && !byId.has(item.id)) byId.set(item.id, item);
  }
  for (const target of targets ?? []) {
    if (!target?.id) continue;
    const existing = byId.get(target.id) ?? target;
    byId.set(target.id, { ...existing, agent: agentId });
  }
  return [...byId.values()];
}

/**
 * Describe any automatic connection or startup the adapter will perform when running `runner`.
 */
export function harnessPilotNote(runner) {
  if (!runner) return "";
  const needsMember = runner.member === false;
  const needsStart = Boolean(runner.local_model) && runner.local_power === "off";
  if (needsMember && needsStart) {
    return `${runner.name} is not in the Council and is switched off. Running will add it to the Council and start its local server.`;
  }
  if (needsStart) {
    return `${runner.name} is switched off. Running will start its local server automatically.`;
  }
  if (needsMember) {
    return `${runner.name} is not in the Council yet. Running will add it to the Council automatically.`;
  }
  return "";
}
