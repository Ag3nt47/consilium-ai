/**
 * A completed command card may collapse once its receipt exists. Prompts collapse as soon as
 * their command finishes; output stays visible until a later message has arrived.
 */
export function commandDisclosure({
  promptShell,
  promptOutcome,
  running = false,
  outputShell,
  outputOutcome,
  collapseOutput = false,
}) {
  if (outputShell && outputOutcome && collapseOutput) {
    return { label: `${outputShell} output`, outcome: outputOutcome };
  }
  if (promptShell && promptOutcome && !running) {
    return { label: `${promptShell} command`, outcome: promptOutcome };
  }
  return null;
}
