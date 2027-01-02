// What is running now, sorted for the terminal drawer and the freeze controls.

/** "12 s", "3 min", "1 h 5 min": how long a run has taken. */
export function howLong(ms) {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/** The runs to show: those at work first, then the finished ones that printed something, newest first. */
export function inOrder(runs) {
  return [...runs].filter((run) => run.ended === null || run.lines.length > 0)
    .sort((a, b) => Number(a.ended !== null) - Number(b.ended !== null) || (b.ended ?? b.started) - (a.ended ?? a.started) || b.id - a.id);
}

/** One line for each AI of the council: what it does, and which of the controls make sense for it. */
export function freezeRows(members, runs, off) {
  return members.map(({ id, name }) => {
    const run = runs.find((one) => one.agent === id && one.what === "turn" && one.ended === null);
    const still = off.includes(id);
    return {
      id, name, since: run ? run.started : null, command: run?.command ?? null,
      state: run ? "working" : still ? "off" : "resting",
      can: { interrupt: Boolean(run), kill: Boolean(run) || !still, restart: Boolean(run) || still },
    };
  });
}

/** What to say after an action. */
export function doneText(action, done, name) {
  const who = name ?? "everything";
  const forced = done.forced ? ` ${done.forced} ${done.forced === 1 ? "program" : "programs"} had to be ended by force.` : "";
  const elsewhere = done.elsewhere ? ` ${done.elsewhere} ${done.elsewhere === 1 ? "turn runs" : "turns run"} in the terminal command and ${done.elsewhere === 1 ? "was" : "were"} asked to stop.` : "";
  if (action === "restart") {
    if (done.asked_again) return `Restarted ${who}.`;
    return done.ended ? "Stopped background work and nobody was asked again." : "Nobody was at work, so nobody was asked again.";
  }
  if (!done.ended && !done.elsewhere) return action === "kill" && name ? `${name} was not at work. It is switched off here until you start it.` : "Nothing was running.";
  return `${action === "kill" ? "Killed" : "Interrupted"} ${who}.${forced}${elsewhere}`;
}
