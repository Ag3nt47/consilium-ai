export interface WorkspacePane {
  path: string;
  title: string | null;
  owners: string[];
}

export interface WorkspaceLayout {
  version: 1;
  panes: WorkspacePane[];
  selected: string | null;
  maximized: string | null;
  chatPercent: number;
  chatOnly: boolean;
  lastSeq: number;
}

export interface WorkspaceCommand {
  action: "open" | "close";
  path: string;
  title: string | null;
}

export const WORKSPACE_LAYOUT_VERSION: 1;
export const DEFAULT_CHAT_PERCENT: number;
export function emptyWorkspaceLayout(): WorkspaceLayout;
export function normalizeWorkspacePath(raw: unknown): string | null;
export function parseWorkspaceCommands(text: string): WorkspaceCommand[];
export function sanitizeWorkspaceLayout(value: unknown): WorkspaceLayout;
export function loadWorkspaceLayout(storage: Pick<Storage, "getItem">, conversation: string | null): WorkspaceLayout;
export function saveWorkspaceLayout(storage: Pick<Storage, "setItem">, conversation: string | null, layout: WorkspaceLayout): void;
export function openWorkspacePane(layout: WorkspaceLayout, path: string, owner: string, title?: string | null): WorkspaceLayout;
export function closeWorkspacePane(layout: WorkspaceLayout, path: string): WorkspaceLayout;
export function resolveWorkspacePane(layout: WorkspaceLayout, requested: string, resolved: string): WorkspaceLayout;
export function moveWorkspacePane(layout: WorkspaceLayout, path: string, offset: number): WorkspaceLayout;
export function applyWorkspaceEvents(layout: WorkspaceLayout, events: Array<{ seq: number; kind: string; sender: string; text: string }>): WorkspaceLayout;
export function visibleWorkspacePanes(layout: WorkspaceLayout): WorkspacePane[];
export function workspaceOverflowPanes(layout: WorkspaceLayout): WorkspacePane[];
