/**
 * The council list in two groups: cloud AIs first, then local AIs, each in the order given.
 * `ordered` is the order the cards are drawn in.
 */
export function councilGroups(members) {
  const cloud = members.filter((member) => !member.local_model);
  const local = members.filter((member) => member.local_model);
  return { cloud, local, ordered: [...cloud, ...local] };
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
