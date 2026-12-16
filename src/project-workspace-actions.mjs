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
  const resolved = await preview(conversation, chosen);
  if (!isCurrent(conversation, root)) return "stale";
  commit(resolved);
  return "opened";
}

/** Append a tokenized route to Tauri's platform-aware custom-protocol origin. */
export function workspacePreviewUrl(origin, route, revision) {
  const base = origin.replace(/\/+$/, "");
  const cleanRoute = route.replace(/^\/+/, "");
  return `${base}/${cleanRoute}?revision=${encodeURIComponent(revision)}`;
}
