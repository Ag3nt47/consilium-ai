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
