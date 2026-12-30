// What the command judge's panel says about each AI's program.

/** Whether a program asks before a command, in a few words and as a tone of the kit. */
export function programState(program, on) {
  if (!program.installed) return { tone: "off", text: "Not installed" };
  if (program.how === "none") return { tone: "warn", text: "Cannot be judged" };
  if (!on) return { tone: "off", text: "Off" };
  if (program.how === "starting") return { tone: "info", text: "Read as it starts" };
  return program.asked === null ? { tone: "info", text: "Not seen yet" } : { tone: "good", text: "Asks before each" };
}

/** One sentence on what that means. */
export function programNote(program) {
  if (program.how === "none") return "It does not show its commands, so none can be read before or while it runs.";
  if (program.how === "starting") return "It offers no way to ask first. A bad command is cut off as it starts, and the turn ends.";
  return program.asked === null
    ? "It will be asked to check with Consilium before every command. Until it has done so once, a bad command also ends the turn."
    : "A refused command never starts. The AI is told why, and its turn goes on.";
}

/** Where a command was caught. */
export function caughtAt(at) {
  return { hook: "Before it ran", stream: "As it started", box: "Command box, waiting" }[at] ?? at;
}
