export type CommandOutcome = "success" | "failed" | "unknown";

export type CommandDisclosure = {
  label: string;
  outcome: CommandOutcome;
};

export function commandDisclosure(options: {
  promptShell?: string | null;
  promptOutcome?: CommandOutcome;
  running?: boolean;
  outputShell?: string | null;
  outputOutcome?: CommandOutcome;
  collapseOutput?: boolean;
}): CommandDisclosure | null;
