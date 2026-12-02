export interface UpdateControlState {
  /** An install is under way. */
  updating: boolean;
  /** The version ready to install, if one is staged. */
  staged: string | null;
  /** A screen-only update is staged. */
  screenUpdate: boolean;
  phase: "checking" | "downloading" | null;
  /** The version being downloaded, when known. */
  downloading: string;
  /** A newer release GitHub reported that isn't staged. */
  available: { version: string; unreleased: boolean } | null;
}

export interface UpdateControl {
  label: string;
  title: string;
  /** What a click does; null while there is nothing to click for. */
  action: "install" | "check" | "open" | null;
  emblem: "checking" | "downloading" | "still";
  tone: "idle" | "busy" | "ready";
}

export function updateControl(state: UpdateControlState): UpdateControl;
