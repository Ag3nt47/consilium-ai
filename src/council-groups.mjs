import catalogue from "../src-tauri/src/red_team.json" with { type: "json" };

export const redTeamCards = catalogue;
const modelCards = redTeamCards.filter((card) => card.kind !== "harness");

export function redTeamCard(model) {
  const key = model.trim().split("/").pop().split(":")[0].toLowerCase();
  return catalogue.find((card) =>
    key === card.id || key === card.name.toLowerCase() || (card.shortName && key === card.shortName.toLowerCase()));
}

const tag = (model) => model.trim().toLowerCase().replace(/^registry\.ollama\.ai\//, "").replace(/^library\//, "").replace(/:latest$/, "");

/** Only live, ordinary Council members belong in the automatic scroll and power group. */
export function councilGroups(members, archives = []) {
  const cloud = members.filter((member) => !member.local_model);
  const redTeam = members.filter((member) => member.local_model && member.red_team);
  const archived = archives.map((item) => {
    const member = members.find((a) => a.ollama_tag && tag(a.ollama_tag) === tag(item.model));
    return { ...item, name: member?.name ?? item.model, red_team: member?.red_team ?? redTeamCard(item.model)?.id };
  });
  const moved = new Set(archives.map((item) => tag(item.model)));
  const local = members.filter((member) => member.local_model && !member.red_team
    && !(member.ollama_tag && moved.has(tag(member.ollama_tag))));
  return { cloud, local, redTeam, archived, ordered: [...cloud, ...local] };
}

/** Catalogue visibility follows configuration, even when an AI cannot currently answer. */
export function redTeamCatalogue(agents, archives = []) {
  const { local, redTeam } = councilGroups(agents, archives);
  const models = modelCards.map((card) => {
    const member = redTeam.find((a) => a.member && a.red_team === card.id);
    const configuredMatch = member ? undefined : redTeam.find((a) => a.red_team === card.id);
    const archive = archives.find((item) => item.red_team === card.id);
    return { card, member, configuredMatch, archive };
  });
  // Keep distinct Council identities, but don't offer to add a tag already in the Council.
  const joined = new Set(agents.filter((a) => a.member && a.ollama_tag).map((a) => tag(a.ollama_tag)));
  const locals = local.filter((a) => a.member || !a.ollama_tag || !joined.has(tag(a.ollama_tag)));
  return { locals, models };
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
