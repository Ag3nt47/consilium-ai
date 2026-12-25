/** True inside the desktop app's window, demo or not. */
export const IN_SHELL: boolean;
/** The demo this page was opened to play, if any. */
export const DEMO_TOUR: "trex" | null;
/** Opens the demo in this window. The page reloads; the AIs' own work carries on untouched. */
export function playDemo(): void;
/** Closes the demo and loads the app again as it was. */
export function closeDemo(): void;
