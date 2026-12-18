import type { ProjectWorkspacePreview, ProjectWorkspaceSaveResult } from "./api";

export function openScopedWorkspaceFile(options: {
  conversation: string;
  root: string;
  pick: (root: string) => Promise<string | null>;
  preview: (conversation: string, path: string, root: string) => Promise<ProjectWorkspacePreview>;
  isCurrent: (conversation: string, root: string) => boolean;
  commit: (preview: ProjectWorkspacePreview) => void;
}): Promise<"opened" | "cancelled" | "stale">;

export function workspacePreviewUrl(origin: string, route: string, revision: string, draftNonce?: string): string;

export function reconcileWorkspaceSave(currentDraft: string, submittedDraft: string, savedContent: string): {
  draft: string;
  dirty: boolean;
  typedDuringSave: boolean;
};

export function completeScopedWorkspaceSave(options: {
  save: () => Promise<ProjectWorkspaceSaveResult>;
  isCurrent: () => boolean;
  apply: (result: ProjectWorkspaceSaveResult) => void;
  fail: (error: unknown) => void;
  settle: () => void;
}): Promise<void>;

export function stageScopedWorkspaceDraft(options: {
  stage: () => Promise<string>;
  isCurrent: () => boolean;
  publish: (nonce: string) => void;
  fail: (error: unknown) => void;
  release: (nonce: string) => Promise<void>;
}): () => void;
