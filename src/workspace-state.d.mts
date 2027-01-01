export interface WorkspacePane {
  path: string;
  title: string | null;
  owners: string[];
  fileRevision: string | null;
  lastActor: string | null;
  lastChangedAt: number | null;
  pendingActor: string | null;
  pendingAt: number | null;
  /** True when only a linked computer named the file, so it may not exist here. Absent when unknown. */
  linked?: boolean;
}

export interface WorkspaceLayout {
  version: 1;
  panes: WorkspacePane[];
  selected: string | null;
  maximized: string | null;
  chatPercent: number;
  chatOnly: boolean;
  /** The empty box, opened by a person so they can type an address. */
  launcher: boolean;
  lastSeq: number;
}

export interface WorkspaceCommand {
  action: "open" | "update" | "close";
  path: string;
  title: string | null;
}

export const WORKSPACE_LAYOUT_VERSION: 1;
export const DEFAULT_CHAT_PERCENT: number;
export function emptyWorkspaceLayout(): WorkspaceLayout;
export type WorkspaceTarget =
  | { kind: "web"; url: string; host: string }
  | { kind: "map"; latitude: number; longitude: number; zoom: number }
  | { kind: "file"; path: string };
export function workspaceCardUpdate(raw: string, title: string): ((layout: WorkspaceLayout) => WorkspaceLayout) | null;
export function workspaceAddress(raw: unknown): string | null;
export function workspaceTarget(path: string): WorkspaceTarget;
export function workspacePaneLabel(path: string): string;
export function workspaceMapEmbedUrl(target: { latitude: number; longitude: number; zoom: number }): string;
export function workspaceAddressFromEntry(raw: unknown): string | null;
export function workspaceIsOpen(layout: WorkspaceLayout): boolean;
export function toggleWorkspace(layout: WorkspaceLayout): WorkspaceLayout;
export function workspaceHasFiles(layout: WorkspaceLayout): boolean;
export function normalizeWorkspacePath(raw: unknown): string | null;
export function parseWorkspaceCommands(text: string): WorkspaceCommand[];
export function sanitizeWorkspaceLayout(value: unknown): WorkspaceLayout;
export function loadWorkspaceLayout(storage: Pick<Storage, "getItem">, conversation: string | null): WorkspaceLayout;
export function saveWorkspaceLayout(storage: Pick<Storage, "setItem">, conversation: string | null, layout: WorkspaceLayout): void;
export function openWorkspacePane(layout: WorkspaceLayout, path: string, owner: string, title?: string | null): WorkspaceLayout;
export function declareWorkspaceChange(layout: WorkspaceLayout, path: string, actor: string, at: number, title?: string | null): WorkspaceLayout;
export function observeWorkspaceRevision(layout: WorkspaceLayout, path: string, revision: string, observedAt: number): WorkspaceLayout;
export function recordWorkspaceRevision(layout: WorkspaceLayout, path: string, revision: string, actor: string, changedAt: number): WorkspaceLayout;
export function closeWorkspacePane(layout: WorkspaceLayout, path: string): WorkspaceLayout;
export function resolveWorkspacePane(layout: WorkspaceLayout, requested: string, resolved: string): WorkspaceLayout;
export function moveWorkspacePane(layout: WorkspaceLayout, path: string, offset: number): WorkspaceLayout;
export function applyWorkspaceEvents(layout: WorkspaceLayout, events: Array<{ seq: number; ts?: number; kind: string; sender: string; text: string; source_event?: string | null }>): WorkspaceLayout;
export function linkedPaneMissingNotice(pane: WorkspacePane, error: string | null): string | null;
export function openLinkedCopy(layout: WorkspaceLayout, path: string, owner: string, title?: string | null): WorkspaceLayout;
export function visibleWorkspacePanes(layout: WorkspaceLayout): WorkspacePane[];
export function workspaceOverflowPanes(layout: WorkspaceLayout): WorkspacePane[];
