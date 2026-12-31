// Which Settings pane to show. It outlives the dialog, so Settings opens where it was left, and
// anything in the window can say where it should open next.
let pane: string | null = null;
const listeners = new Set<() => void>();

/** `pane` is the short name ("access") or the heading's id ("settings-access"). */
export function chooseSettingsPane(next: string) {
  const id = next.startsWith("settings-") ? next : `settings-${next}`;
  if (id === pane) return;
  pane = id;
  listeners.forEach((tell) => tell());
}
export const readSettingsPane = () => pane;
export const subscribeSettingsPane = (tell: () => void) => { listeners.add(tell); return () => { listeners.delete(tell); }; };
