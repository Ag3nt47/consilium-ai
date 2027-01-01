import { createContext } from "react";

/** Only chat cards receive the active conversation's address opener. No window-wide events. */
export const WorkspaceCardOpen = createContext<((address: string, title: string) => boolean) | null>(null);
