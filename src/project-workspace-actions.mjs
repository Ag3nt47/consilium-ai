/** Keep an async picker result bound to the conversation and project that opened it. */
export async function openScopedWorkspaceFile({
  conversation,
  root,
  pick,
  preview,
  isCurrent,
  commit,
}) {
  const chosen = await pick(root);
  if (!chosen) return "cancelled";
  if (!isCurrent(conversation, root)) return "stale";
  const resolved = await preview(conversation, chosen, root);
  if (!isCurrent(conversation, root)) return "stale";
  commit(resolved);
  return "opened";
}

/** Apply a save's result and callbacks only while its original editor generation is live. */
export async function completeScopedWorkspaceSave({ save, isCurrent, apply, fail, settle }) {
  try {
    const result = await save();
    if (isCurrent()) apply(result);
  } catch (error) {
    if (isCurrent()) fail(error);
  } finally {
    if (isCurrent()) settle();
  }
}

/** Append a tokenized route to Tauri's platform-aware custom-protocol origin. */
export function workspacePreviewUrl(origin, route, revision) {
  const base = origin.replace(/\/+$/, "");
  const cleanRoute = route.replace(/^\/+/, "");
  return `${base}/${cleanRoute}?revision=${encodeURIComponent(revision)}`;
}

/** Preserve edits typed after Save was pressed while advancing the optimistic base revision. */
export function reconcileWorkspaceSave(currentDraft, submittedDraft, savedContent) {
  const typedDuringSave = currentDraft !== submittedDraft;
  const draft = typedDuringSave ? currentDraft : savedContent;
  return {
    draft,
    dirty: draft !== savedContent,
    typedDuringSave,
  };
}
