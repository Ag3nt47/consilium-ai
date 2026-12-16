import type { ProjectWorkspacePreview } from "./api";

export function openScopedWorkspaceFile(options: {
  conversation: string;
  root: string;
  pick: (root: string) => Promise<string | null>;
  preview: (conversation: string, path: string) => Promise<ProjectWorkspacePreview>;
  isCurrent: (conversation: string, root: string) => boolean;
  commit: (preview: ProjectWorkspacePreview) => void;
}): Promise<"opened" | "cancelled" | "stale">;

export function workspacePreviewUrl(origin: string, route: string, revision: string): string;

export function reconcileWorkspaceSave(currentDraft: string, submittedDraft: string, savedContent: string): {
  draft: string;
  dirty: boolean;
  typedDuringSave: boolean;
};
