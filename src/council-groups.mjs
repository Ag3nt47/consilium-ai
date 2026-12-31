import { blueModel } from "./blue-models.mjs";

const tag = (model) => model.trim().toLowerCase().replace(/^registry\.ollama\.ai\//, "").replace(/^library\//, "").replace(/:latest$/, "");

/** Only live, ordinary Council members belong in the automatic scroll and power group. */
export function councilGroups(members, archives = []) {
  const cloud = members.filter((member) => !member.local_model && !member.red_team);
  const redTeam = members.filter((member) => member.local_model && member.red_team);
  const archived = archives.map((item) => {
    const member = members.find((a) => a.ollama_tag && tag(a.ollama_tag) === tag(item.model));
    const red_team = member?.red_team ?? item.red_team;
    return { ...item, name: member?.name ?? item.model, red_team,
      blue_team: red_team ? undefined : blueModel(item.model)?.id };
  });
  const moved = new Set(archives.map((item) => tag(item.model)));
  const live = members.filter((member) => member.local_model && !member.red_team
    && !(member.ollama_tag && moved.has(tag(member.ollama_tag))));
  const blueTeam = live.filter((member) => blueModel(member.ollama_tag));
  const local = live.filter((member) => !blueModel(member.ollama_tag));
  return { cloud, local, redTeam, blueTeam, archived, ordered: [...cloud, ...local] };
}

/** Offer one discovery entry per model, while preserving explicitly configured pilots. */
export function switchBladeLocalModels(agents, archives, assigned) {
  const { local } = councilGroups(agents, archives);
  const seen = new Set(local.filter((agent) => agent.member || agent.id === assigned)
    .map((agent) => agent.ollama_tag && tag(agent.ollama_tag)));
  return local.filter((agent) => {
    if (agent.member || agent.id === assigned || !agent.ollama_tag) return true;
    const model = tag(agent.ollama_tag);
    if (seen.has(model)) return false;
    seen.add(model);
    return true;
  });
}

/**
 * Configured local AIs shown in Red Team AI even when switched off or not yet in the Council.
 * Council members take priority over non-member aliases for the same Ollama tag, and archived
 * tags stay in recovery.
 */
export function redTeamLocalModels(agents, archives = []) {
  const moved = new Set(archives.map((item) => tag(item.model)));
  const seenTags = new Set();
  const ordered = [
    ...agents.filter((agent) => agent.local_model && !agent.red_team && agent.member),
    ...agents.filter((agent) => agent.local_model && !agent.red_team && !agent.member),
  ];
  const locals = [];
  for (const agent of ordered) {
    const canonical = agent.ollama_tag ? tag(agent.ollama_tag) : "";
    if (canonical && (moved.has(canonical) || seenTags.has(canonical))) continue;
    if (canonical) seenTags.add(canonical);
    locals.push(agent);
  }
  return locals;
}

/**
 * What the Local AIs divider's two buttons can do. Only a model with `local_power` is one this
 * computer switches; a model on another computer has no switch here.
 */
export function localPowerSwitches(local, pending) {
  const switched = local.filter((member) => member.local_power === "on" || member.local_power === "off" || member.local_power === "starting");
  const off = switched.filter((member) => member.local_power === "off").length;
  const starting = switched.filter((member) => member.local_power === "starting").length;
  const on = switched.length - off - starting;
  return {
    total: switched.length,
    on,
    starting,
    // Turn Off stays available during a Turn On: it is how a start in progress is cancelled.
    canTurnOn: pending === null && off > 0,
    canTurnOff: pending !== "off" && (pending === "on" || on + starting > 0),
    status: switched.length === 0
      ? ""
      : pending === "on" || starting > 0
        ? `starting · ${on}/${switched.length} on`
        : pending === "off"
          ? "turning off"
          : `${on}/${switched.length} on`,
  };
}
