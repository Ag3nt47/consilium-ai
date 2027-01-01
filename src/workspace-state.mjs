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
    launcher: false,
    lastSeq: 0,
  };
}

/** Longest web address a pane keeps. */
const MAX_ADDRESS_LENGTH = 2000;
const DEFAULT_MAP_ZOOM = 12;
const MAP_TARGET = /^map(?::|\s)\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)(?:\s*,\s*(\d{1,2}))?$/i;
/** Schemes that are never a file in the project and never something a pane may load. */
const REFUSED_SCHEME = /^(?:javascript|data|vbscript|file|blob|about|view-source|chrome|edge|ms-[a-z-]+):/i;

/**
 * The workspace shows more than project files: a pane can also hold a web page or a map. Those
 * are named by an address instead of a path. This returns the one spelling of an address that
 * panes are keyed by, or null when the text is not an address a pane may show:
 *
 *  - a web page: `https://…` only. Plain http would be loaded in the clear inside the app, and
 *    an address carrying a user name or password is refused so sign-in details never end up in
 *    a pane's name, the saved layout or the chat.
 *  - a map: `map:<latitude>,<longitude>[,<zoom>]`, also written `map 48.85, 2.35`.
 */
export function workspaceAddress(raw) {
  const text = String(raw ?? "").trim();
  if (!text || text.length > MAX_ADDRESS_LENGTH || text.includes("\0")) return null;
  const map = MAP_TARGET.exec(text);
  if (map) {
    const latitude = Number(map[1]);
    const longitude = Number(map[2]);
    const zoom = map[3] === undefined ? DEFAULT_MAP_ZOOM : Number(map[3]);
    if (Math.abs(latitude) > 90 || Math.abs(longitude) > 180 || zoom < 1 || zoom > 19) return null;
    return `map:${latitude},${longitude},${zoom}`;
  }
  if (!/^https:\/\//i.test(text) || /\s/.test(text)) return null;
  try {
    const url = new URL(text);
    if (url.protocol !== "https:" || !url.hostname || url.username || url.password) return null;
    // Consilium's own pages and its project-file previews are served from localhost names. A pane
    // must never frame those as a web page, because a web pane runs with its site's own origin.
    if (/(^|\.)localhost\.?$/i.test(url.hostname)) return null;
    return url.href.length <= MAX_ADDRESS_LENGTH ? url.href : null;
  } catch {
    return null;
  }
}

/**
 * What a pane shows, from its key: `{ kind: "web", url, host }`, `{ kind: "map", latitude,
 * longitude, zoom }` or `{ kind: "file", path }`.
 */
export function workspaceTarget(path) {
  const key = String(path ?? "");
  const map = /^map:(-?[\d.]+),(-?[\d.]+),(\d+)$/.exec(key);
  if (map) return { kind: "map", latitude: Number(map[1]), longitude: Number(map[2]), zoom: Number(map[3]) };
  if (key.startsWith("https://")) {
    try {
      return { kind: "web", url: key, host: new URL(key).hostname };
    } catch {
      // Fall through: a key that is not a URL after all is treated as a file name.
    }
  }
  return { kind: "file", path: key };
}

/** The name a pane shows when nobody gave it a title. */
export function workspacePaneLabel(path) {
  const target = workspaceTarget(path);
  if (target.kind === "web") return target.host.replace(/^www\./, "");
  if (target.kind === "map") return `Map ${target.latitude}, ${target.longitude}`;
  return target.path.split("/").pop() || target.path;
}

/**
 * The address of an embeddable OpenStreetMap view centred on a map pane's point. The view shown
 * is about 900 by 600 map pixels at the pane's zoom, with a marker on the point.
 */
export function workspaceMapEmbedUrl(target) {
  const degreesPerPixel = 360 / (256 * 2 ** target.zoom);
  const halfWidth = degreesPerPixel * 450;
  // Lines of latitude are closer together on screen away from the equator.
  const halfHeight = degreesPerPixel * 300 * Math.max(0.1, Math.cos((target.latitude * Math.PI) / 180));
  const round = (value) => Math.round(value * 1e5) / 1e5;
  const west = round(Math.max(-180, target.longitude - halfWidth));
  const east = round(Math.min(180, target.longitude + halfWidth));
  const south = round(Math.max(-85, target.latitude - halfHeight));
  const north = round(Math.min(85, target.latitude + halfHeight));
  return `https://www.openstreetmap.org/export/embed.html?bbox=${west}%2C${south}%2C${east}%2C${north}`
    + `&layer=mapnik&marker=${target.latitude}%2C${target.longitude}`;
}

/**
 * What a person typed into the workspace's address box, as a pane key: a map, or a web address
 * with `https://` added when they left it off. Files are opened with the file picker, not here,
 * because a bare name such as `notes.md` cannot be told apart from a site.
 */
export function workspaceAddressFromEntry(raw) {
  const text = String(raw ?? "").trim();
  if (!text) return null;
  const direct = workspaceAddress(text);
  if (direct) return direct;
  if (/^[a-z][a-z0-9+.-]*:/i.test(text) || /\s/.test(text)) return null;
  return /^[a-z0-9-]+(\.[a-z0-9-]+)+(?::\d+)?(?:[/?#]|$)/i.test(text) ? workspaceAddress(`https://${text}`) : null;
}

export function normalizeWorkspacePath(raw) {
  let path = String(raw ?? "").trim();
  if ((path.startsWith('"') && path.endsWith('"')) || (path.startsWith("'") && path.endsWith("'"))) {
    path = path.slice(1, -1).trim();
  }
  const address = workspaceAddress(path);
  if (address) return address;
  // Anything else that names a scheme is not a file: an http page, a refused address, script.
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(path) || REFUSED_SCHEME.test(path) || /^map(?::|\s+-?\d)/i.test(path)) return null;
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
    ...(typeof value?.linked === "boolean" ? { linked: value.linked } : {}),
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
    // The empty box is only worth restoring while it is still empty.
    launcher: Boolean(value.launcher) && panes.length === 0,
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

/** A live card may open an address only. Never reinterpret a malformed URL as a project file. */
export function workspaceCardUpdate(raw, title) {
  const address = workspaceAddress(raw);
  if (!address || workspaceTarget(address).kind === "file") return null;
  // If another pane filled the workspace, reveal the requested one without closing its neighbours.
  return (layout) => openWorkspacePane({ ...layout, maximized: null }, address, "human", title);
}

export function openWorkspacePane(layout, path, owner, title = null) {
  return addWorkspacePane(layout, path, owner, title, owner === "human");
}

function addWorkspacePane(layout, path, owner, title, openedHere) {
  const normalized = normalizeWorkspacePath(path);
  if (!normalized) return layout;
  const panes = [...layout.panes];
  const index = panes.findIndex((pane) => pane.path === normalized);
  if (index >= 0) {
    const existing = panes[index];
    panes[index] = {
      ...existing,
      ...(openedHere && existing.linked ? { linked: false } : {}),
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
  return { ...layout, panes, selected: normalized, chatOnly: false, launcher: false };
}

/** Records who says they changed a file. The next observed revision binds the claim to bytes. */
export function declareWorkspaceChange(layout, path, actor, at, title = null) {
  // A message from "human" can also come from a linked computer. Its event tells us which.
  const opened = addWorkspacePane(layout, path, actor, title, false);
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

/**
 * Records whether only a linked computer named a pane's file (true), so the file may not exist
 * here, or someone on this computer did (false).
 */
function setPaneLinked(layout, path, linked) {
  if (!layout.panes.some((pane) => pane.path === path && pane.linked !== linked)) return layout;
  return {
    ...layout,
    panes: layout.panes.map((pane) => pane.path === path ? { ...pane, linked } : pane),
  };
}

/**
 * Whether it is still unknown which computer named a pane's file. True for panes saved before
 * that was recorded, unless a person opened the file or it has been shown here.
 */
function paneOriginUnknown(pane) {
  return pane.linked === undefined && !pane.fileRevision && !pane.owners.includes("human")
    && workspaceTarget(pane.path).kind === "file";
}

/** Works out where older saved panes came from, using messages the layout has already applied. */
function settleSavedPanes(layout, events) {
  const unknown = new Set(layout.panes.filter(paneOriginUnknown).map((pane) => pane.path));
  if (!unknown.size) return layout;
  const origins = new Map();
  for (const event of [...events].sort((left, right) => left.seq - right.seq)) {
    if (event.kind !== "message" || !(event.seq <= layout.lastSeq)) continue;
    for (const command of parseWorkspaceCommands(event.text)) {
      if (!unknown.has(command.path)) continue;
      if (command.action === "close") {
        // Whatever opened the pane before this has no say in the one open now.
        origins.delete(command.path);
        continue;
      }
      // One message from this computer is enough to make the file its own.
      origins.set(command.path, Boolean(event.source_event) && origins.get(command.path) !== false);
    }
  }
  let next = layout;
  for (const [path, linked] of origins) next = setPaneLinked(next, path, linked);
  return next;
}

/**
 * What to show when a pane named by a linked computer has no file here, or null when the failure
 * is something else and should be shown as it is. Both systems number "not found" 2, and Windows
 * numbers a missing folder 3.
 */
export function linkedPaneMissingNotice(pane, error) {
  if (!pane?.linked || !/\(os error [23]\)/.test(String(error ?? ""))) return null;
  return `${pane.path} is on a linked computer and isn't in this computer's project folder. `
    + "To see it here, open it in the workspace on that computer and choose Share.";
}

/**
 * Opens the copy a linked computer shared. It takes the place of the pane that was waiting for
 * that file, unless the file also exists here and that pane has already shown it.
 */
export function openLinkedCopy(layout, path, owner, title = null) {
  const normalized = normalizeWorkspacePath(path);
  const original = /^@linked\/[^/]+\/(.+)$/.exec(normalized ?? "")?.[1];
  const waiting = layout.panes.find((pane) => pane.path === original && pane.linked && !pane.fileRevision);
  const opened = openWorkspacePane(layout, path, owner, title);
  return waiting ? closeWorkspacePane(opened, waiting.path) : opened;
}

export function applyWorkspaceEvents(layout, events) {
  let next = settleSavedPanes(layout, events);
  let lastSeq = layout.lastSeq;
  for (const event of [...events].sort((left, right) => left.seq - right.seq)) {
    if (!Number.isFinite(event.seq) || event.seq <= layout.lastSeq) continue;
    lastSeq = Math.max(lastSeq, event.seq);
    if (event.kind !== "message") continue;
    for (const command of parseWorkspaceCommands(event.text)) {
      if (command.action === "close") {
        next = closeWorkspacePane(next, command.path);
        continue;
      }
      const existing = next.panes.find((pane) => pane.path === command.path);
      next = declareWorkspaceChange(next, command.path, event.sender, event.ts, command.title);
      if (workspaceTarget(command.path).kind !== "file") continue;
      if (!event.source_event) next = setPaneLinked(next, command.path, false);
      else if (!existing || paneOriginUnknown(existing)) next = setPaneLinked(next, command.path, true);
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

/** Whether the workspace has anything to draw: a pane, or the empty box a person opened. */
export function workspaceIsOpen(layout) {
  return layout.panes.length > 0 || Boolean(layout.launcher);
}

/** What the Workspace button does: opens the workspace, or puts it away with its panes kept. */
export function toggleWorkspace(layout) {
  const visible = workspaceIsOpen(layout) && !layout.chatOnly;
  if (!layout.panes.length) return { ...layout, launcher: !visible, chatOnly: false };
  return { ...layout, chatOnly: visible };
}

/** Whether any pane is a project file, which needs the conversation's project folder. */
export function workspaceHasFiles(layout) {
  return layout.panes.some((pane) => workspaceTarget(pane.path).kind === "file");
}
