import { workspaceAddress } from "./workspace-state.mjs";

const OPEN_EVENT = "consilium-workspace-open";

type OpenRequest = { address: string; title: string };

/**
 * Asks the open conversation's workspace to show a web page or a map. A chat card cannot frame
 * one itself: the main web view is kept off the network (main_view.rs), and only a workspace pane
 * gets a web view of its own. False when the address is not one a pane may show.
 */
export function openInWorkspace(raw: string, title: string): boolean {
  const address = workspaceAddress(raw);
  if (!address) return false;
  window.dispatchEvent(new CustomEvent<OpenRequest>(OPEN_EVENT, { detail: { address, title } }));
  return true;
}

export function onOpenInWorkspace(open: (request: OpenRequest) => void): () => void {
  const listen = (event: Event) => open((event as CustomEvent<OpenRequest>).detail);
  window.addEventListener(OPEN_EVENT, listen);
  return () => window.removeEventListener(OPEN_EVENT, listen);
}
