export const WORKSPACE_LAYOUT_VERSION = 1;
export const DEFAULT_CHAT_PERCENT = 38;
const STORAGE_PREFIX = "consilium.project-workspace.v1.";

export function emptyWorkspaceLayout() {
  return {
    version: WORKSPACE_LAYOUT_VERSION,
    panes: [],
    selected: null,
    maximized: null,
    chatPercent: DEFAULT_CHAT_PERCENT,
    chatOnly: false,
    lastSeq: 0,
  };
}

export function normalizeWorkspacePath(raw) {
  let path = String(raw ?? "").trim();
  if ((path.startsWith('"') && path.endsWith('"')) || (path.startsWith("'") && path.endsWith("'"))) {
    path = path.slice(1, -1).trim();
  }
  path = path.replaceAll("\\", "/").replace(/^\.\//, "").replace(/\/{2,}/g, "/");
  return path && !path.includes("\0") ? path : null;
}

function quoted(value) {
  const trimmed = value.trim();
  if ((trimmed.startsWith('"') && trimmed.endsWith('"')) || (trimmed.startsWith("'") && trimmed.endsWith("'"))) {
    return trimmed.slice(1, -1).trim();
  }
  return trimmed;
}

function pathAndTitle(argument) {
  const quotedPath = /^(["'])(.*?)\1(?:\s+as\s+(.+))?$/i.exec(argument.trim());
  if (quotedPath) return { path: normalizeWorkspacePath(quotedPath[2]), title: quotedPath[3] ? quoted(quotedPath[3]) : null };
  const parts = argument.trim().split(/\s+as\s+/i);
  const title = parts.length > 1 ? quoted(parts.pop()) : null;
  return { path: normalizeWorkspacePath(parts.join(" as ")), title: title || null };
}

/** Parses only standalone directives outside fenced code, so examples never open a pane. */
export function parseWorkspaceCommands(text) {
  const commands = [];
  let fence = null;
  for (const line of String(text ?? "").split(/\r?\n/)) {
    const marker = /^\s*(`{3,}|~{3,})/.exec(line)?.[1] ?? null;
    if (marker) {
      if (!fence) fence = marker[0];
      else if (marker[0] === fence) fence = null;
      continue;
    }
    if (fence) continue;
    const match = /^\s*WORKSPACE:\s*(open|update|close)\s+(.+?)\s*$/i.exec(line);
    if (!match) continue;
    const action = match[1].toLowerCase();
    const parsed = pathAndTitle(match[2]);
    if (!parsed.path) continue;
    commands.push({ action, path: parsed.path, title: parsed.title });
  }
  return commands;
}

function sanitizePane(value) {
  const path = normalizeWorkspacePath(value?.path);
  if (!path) return null;
  const owners = Array.isArray(value?.owners)
    ? [...new Set(value.owners.map(String).filter(Boolean))].slice(0, 12)
    : [];
  return {
    path,
    title: typeof value?.title === "string" && value.title.trim() ? value.title.trim().slice(0, 120) : null,
    owners,
    fileRevision: typeof value?.fileRevision === "string" && value.fileRevision ? value.fileRevision.slice(0, 128) : null,
    lastActor: typeof value?.lastActor === "string" && value.lastActor ? value.lastActor.slice(0, 80) : null,
    lastChangedAt: Math.max(0, Number(value?.lastChangedAt) || 0) || null,
    pendingActor: typeof value?.pendingActor === "string" && value.pendingActor ? value.pendingActor.slice(0, 80) : null,
    pendingAt: Math.max(0, Number(value?.pendingAt) || 0) || null,
  };
}

export function sanitizeWorkspaceLayout(value) {
  const fallback = emptyWorkspaceLayout();
  if (!value || value.version !== WORKSPACE_LAYOUT_VERSION || !Array.isArray(value.panes)) return fallback;
  const panes = [];
  for (const item of value.panes) {
    const pane = sanitizePane(item);
    if (pane && !panes.some((existing) => existing.path === pane.path)) panes.push(pane);
    if (panes.length >= 24) break;
  }
  const selected = panes.some((pane) => pane.path === value.selected) ? value.selected : panes[0]?.path ?? null;
  return {
    version: WORKSPACE_LAYOUT_VERSION,
    panes,
    selected,
    maximized: panes.some((pane) => pane.path === value.maximized) ? value.maximized : null,
    chatPercent: Math.max(28, Math.min(72, Number(value.chatPercent) || DEFAULT_CHAT_PERCENT)),
    chatOnly: Boolean(value.chatOnly),
    lastSeq: Math.max(0, Number(value.lastSeq) || 0),
  };
}

export function loadWorkspaceLayout(storage, conversation) {
  if (!conversation) return emptyWorkspaceLayout();
  try {
    return sanitizeWorkspaceLayout(JSON.parse(storage.getItem(`${STORAGE_PREFIX}${conversation}`) || "null"));
  } catch {
    return emptyWorkspaceLayout();
  }
}

export function saveWorkspaceLayout(storage, conversation, layout) {
  if (!conversation) return;
  try {
    storage.setItem(`${STORAGE_PREFIX}${conversation}`, JSON.stringify(sanitizeWorkspaceLayout(layout)));
  } catch {
    // The live layout still works if local storage is full or unavailable.
  }
}

export function openWorkspacePane(layout, path, owner, title = null) {
  const normalized = normalizeWorkspacePath(path);
  if (!normalized) return layout;
  const panes = [...layout.panes];
  const index = panes.findIndex((pane) => pane.path === normalized);
  if (index >= 0) {
    const existing = panes[index];
    panes[index] = {
      ...existing,
      title: title || existing.title,
      owners: owner && !existing.owners.includes(owner) ? [...existing.owners, owner] : existing.owners,
    };
  } else {
    panes.push({
      path: normalized,
      title: title || null,
      owners: owner ? [owner] : [],
      fileRevision: null,
      lastActor: null,
      lastChangedAt: null,
      pendingActor: null,
      pendingAt: null,
    });
  }
  return { ...layout, panes, selected: normalized, chatOnly: false };
}

/** Records who says they changed a file. The next observed revision binds the claim to bytes. */
export function declareWorkspaceChange(layout, path, actor, at, title = null) {
  const opened = openWorkspacePane(layout, path, actor, title);
  const normalized = normalizeWorkspacePath(path);
  if (!normalized || !actor) return opened;
  return {
    ...opened,
    panes: opened.panes.map((pane) => pane.path === normalized
      ? { ...pane, pendingActor: actor, pendingAt: Math.max(0, Number(at) || 0) || null }
      : pane),
  };
}

/** Applies a revision seen by the live reader without guessing an AI when nobody claimed it. */
export function observeWorkspaceRevision(layout, path, revision, observedAt) {
  const normalized = normalizeWorkspacePath(path);
  if (!normalized || !revision) return layout;
  let changed = false;
  const panes = layout.panes.map((pane) => {
    if (pane.path !== normalized) return pane;
    const pending = pane.pendingActor;
    if (pane.fileRevision === revision && !pending) return pane;
    changed = true;
    if (!pane.fileRevision) {
      return {
        ...pane,
        fileRevision: revision,
        lastActor: pending || pane.lastActor,
        lastChangedAt: pending ? (pane.pendingAt || observedAt) : pane.lastChangedAt,
        pendingActor: null,
        pendingAt: null,
      };
    }
    return {
      ...pane,
      fileRevision: revision,
      lastActor: pending || "external",
      lastChangedAt: pending ? (pane.pendingAt || observedAt) : observedAt,
      pendingActor: null,
      pendingAt: null,
    };
  });
  return changed ? { ...layout, panes } : layout;
}

/** A successful in-app save has exact authorship and does not wait for the polling reader. */
export function recordWorkspaceRevision(layout, path, revision, actor, changedAt) {
  const opened = openWorkspacePane(layout, path, actor);
  const normalized = normalizeWorkspacePath(path);
  if (!normalized || !revision || !actor) return opened;
  return {
    ...opened,
    panes: opened.panes.map((pane) => pane.path === normalized
      ? {
        ...pane,
        fileRevision: revision,
        lastActor: actor,
        lastChangedAt: Math.max(0, Number(changedAt) || 0) || null,
        pendingActor: null,
        pendingAt: null,
      }
      : pane),
  };
}

export function closeWorkspacePane(layout, path) {
  const normalized = normalizeWorkspacePath(path);
  if (!normalized) return layout;
  const panes = layout.panes.filter((pane) => pane.path !== normalized);
  const selected = layout.selected === normalized ? panes[0]?.path ?? null : layout.selected;
  return {
    ...layout,
    panes,
    selected,
    maximized: layout.maximized === normalized ? null : layout.maximized,
    chatOnly: panes.length ? layout.chatOnly : false,
  };
}

export function resolveWorkspacePane(layout, requested, resolved) {
  const from = normalizeWorkspacePath(requested);
  const to = normalizeWorkspacePath(resolved);
  if (!from || !to || from === to) return layout;
  const source = layout.panes.find((pane) => pane.path === from);
  if (!source) return layout;
  const without = layout.panes.filter((pane) => pane.path !== from && pane.path !== to);
  const existing = layout.panes.find((pane) => pane.path === to);
  const merged = {
    path: to,
    title: source.title || existing?.title || null,
    owners: [...new Set([...(existing?.owners ?? []), ...source.owners])],
    fileRevision: source.fileRevision || existing?.fileRevision || null,
    lastActor: source.lastActor || existing?.lastActor || null,
    lastChangedAt: source.lastChangedAt || existing?.lastChangedAt || null,
    pendingActor: source.pendingActor || existing?.pendingActor || null,
    pendingAt: source.pendingAt || existing?.pendingAt || null,
  };
  const originalIndex = layout.panes.findIndex((pane) => pane.path === from);
  without.splice(Math.min(originalIndex, without.length), 0, merged);
  return {
    ...layout,
    panes: without,
    selected: layout.selected === from ? to : layout.selected,
    maximized: layout.maximized === from ? to : layout.maximized,
  };
}

export function moveWorkspacePane(layout, path, offset) {
  const index = layout.panes.findIndex((pane) => pane.path === path);
  const target = Math.max(0, Math.min(layout.panes.length - 1, index + offset));
  if (index < 0 || target === index) return layout;
  const panes = [...layout.panes];
  const [pane] = panes.splice(index, 1);
  panes.splice(target, 0, pane);
  return { ...layout, panes };
}

export function applyWorkspaceEvents(layout, events) {
  let next = layout;
  let lastSeq = layout.lastSeq;
  for (const event of [...events].sort((left, right) => left.seq - right.seq)) {
    if (!Number.isFinite(event.seq) || event.seq <= layout.lastSeq) continue;
    lastSeq = Math.max(lastSeq, event.seq);
    if (event.kind !== "message") continue;
    for (const command of parseWorkspaceCommands(event.text)) {
      next = command.action === "close"
        ? closeWorkspacePane(next, command.path)
        : declareWorkspaceChange(next, command.path, event.sender, event.ts, command.title);
    }
  }
  return lastSeq === next.lastSeq ? next : { ...next, lastSeq };
}

export function visibleWorkspacePanes(layout) {
  if (layout.maximized) {
    const pane = layout.panes.find((item) => item.path === layout.maximized);
    return pane ? [pane] : [];
  }
  if (layout.panes.length <= 4) return layout.panes;
  const overflow = layout.panes.slice(3);
  const selected = overflow.find((pane) => pane.path === layout.selected) ?? overflow[0];
  return [...layout.panes.slice(0, 3), selected];
}

export function workspaceOverflowPanes(layout) {
  return layout.panes.length > 4 ? layout.panes.slice(3) : [];
}
