const TERMINAL_KINDS = new Set(["idle", "complete", "completed", "done", "stopped", "cancelled", "canceled", "failed", "error"]);

/** Only the selected conversation's current workers belong in its progress box. */
export function getProgressEntries(conversation, turn, activities) {
  if (!conversation || turn?.conversation !== conversation || turn.state !== "running") return [];
  const ids = turn.agents?.length ? turn.agents : turn.agent ? [turn.agent] : [];
  return [...new Set(ids)].flatMap((id) => {
    const candidate = activities[id];
    const activity = candidate?.conversation === conversation ? candidate : undefined;
    if (activity && TERMINAL_KINDS.has(activity.kind)) return [];
    const plan = activity?.progress;
    const validPlan = plan && Number.isSafeInteger(plan.total) && plan.total > 0
      && Number.isSafeInteger(plan.completed) && plan.completed >= 0 && plan.completed <= plan.total;
    const task = plan?.current_task?.trim()
      || (validPlan ? (plan.completed === plan.total ? "Preparing final reply" : "Following reported plan")
        : activity?.label?.trim() || "Waiting for task details");
    return [{
      id, activity, task,
      percent: validPlan ? Math.floor(plan.completed / plan.total * 100) : null,
      completed: validPlan ? plan.completed : null,
      total: validPlan ? plan.total : null,
    }];
  });
}

/** Linked computers publish structured activities; old peers without them remain unknown. */
export function getPeerProgressEntries(conversation, peers) {
  if (!conversation) return [];
  return peers.filter((peer) => peer.connected).flatMap((peer) => {
    const activities = (peer.work_activities ?? []).filter((activity) => activity.conversation === conversation);
    return getProgressEntries(conversation, {
      conversation, state: "running", agents: activities.map((activity) => activity.agent),
    }, Object.fromEntries(activities.map((activity) => [activity.agent, activity])))
      .map((entry) => ({ ...entry, node: peer.node_id, computer: peer.name }));
  });
}

/** Keep remote model identity attached to its authenticated originating node. */
export function observedLinkedAgents(events) {
  const observed = new Map();
  for (const event of events) {
    const match = event.source_event?.match(/^ev:([a-zA-Z0-9._-]{1,64})\/[a-zA-Z0-9._-]{1,128}$/);
    if (event.via && match && (event.kind === "message" || event.kind === "error")
      && event.sender !== "human" && event.sender !== "consilium") {
      observed.set(`${match[1]}/${event.sender}`, { node: match[1], agent: event.sender });
    }
  }
  return [...observed.values()];
}

/** A stopped remote worker remains controllable via its saved switch even after its activity ends. */
export function getLinkedCouncilEntries(conversation, peers, observed, states) {
  if (!conversation) return [];
  const byNode = new Map(peers.map((peer) => [peer.node_id, peer]));
  const entries = new Map();
  const add = (node, agent) => {
    const peer = byNode.get(node);
    if (peer && agent !== "human" && agent !== "consilium") {
      entries.set(`${node}/${agent}`, { node, agent, computer: peer.name });
    }
  };
  for (const model of observed) add(model.node, model.agent);
  for (const activity of getPeerProgressEntries(conversation, peers)) add(activity.node, activity.id);
  for (const state of states) add(state.node, state.agent);
  return [...entries.values()];
}

/** A delayed window-restore response must not replace a newer live progress event. */
export function mergeActivitySnapshot(conversation, previous, snapshot) {
  const next = Object.fromEntries(Object.entries(previous).filter(([, activity]) => activity.conversation === conversation));
  for (const activity of snapshot) {
    if (activity.conversation !== conversation) continue;
    if (!next[activity.agent] || activity.updated_at >= next[activity.agent].updated_at) next[activity.agent] = activity;
  }
  return next;
}
