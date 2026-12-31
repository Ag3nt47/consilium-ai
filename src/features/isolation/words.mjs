// The words of the isolation ladder.

export const RUNGS = [
  { id: "machine", name: "Virtual machine", keeps: "A system kernel of its own. Writes only the project folder." },
  { id: "container", name: "Container", keeps: "Sees nothing but the project folder. Has no rights on this computer." },
  { id: "sandbox", name: "System sandbox", keeps: "Reads this computer, except the usual places for keys and sign-ins. Writes only the project folder." },
  { id: "copy", name: "Throwaway copy", keeps: "Protects the project folder only. The command can still reach the rest of this computer." },
];
export const rungName = (id) => RUNGS.find((rung) => rung.id === id)?.name ?? id;

/** One sentence on what a command box runs in here, or why it would not run. */
export function usedText(view, on) {
  if (!on) return "Off. Command boxes run directly on this computer.";
  if (view.used) return `A command box runs in: ${rungName(view.used).toLowerCase()}.`;
  if (view.rungs.some((row) => row.state === "untested")) return "Not tested yet. The first command box tests what this computer has, or press Test now.";
  return "Nothing as strong as you ask for works here, so command boxes do not run.";
}

/** A row's badge. Nothing is in use while the switch is off. */
export function rungState(row, view, on) {
  const at = RUNGS.findIndex((rung) => rung.id === row.rung), floor = RUNGS.findIndex((rung) => rung.id === view.settings.floor);
  if (at > floor) return { tone: "off", text: "Weaker than you accept" };
  if (row.state === "untested") return { tone: "info", text: "Not tested" };
  if (row.state === "missing") return { tone: "off", text: "Not available" };
  return on && view.used === row.rung ? { tone: "good", text: "In use" } : { tone: "plain", text: "Works" };
}
