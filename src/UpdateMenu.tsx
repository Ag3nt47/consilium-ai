// Hover menu for the update button. Hovering the button reveals three options above it; the
// button itself still checks for updates on click. "Choose GitHub project" opens a cascading
// folder browser: hovering a folder opens the next level beside it, like a desktop file picker.
// Clicking a project focuses the council on it; ticking several focuses them together.
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { api, type ProjectEntry } from "./api";

const OPEN_DELAY = 90;
const CLOSE_DELAY = 320;
const EXPAND_DELAY = 140;

/** Folder listings, kept for the session: the tree changes rarely and hovering re-asks often. */
const listings = new Map<string, Promise<ProjectEntry[]>>();
function listFolder(workspace: string, path?: string): Promise<ProjectEntry[]> {
  const key = `${workspace}\u0000${path ?? ""}`;
  let found = listings.get(key);
  if (!found) {
    found = api.projectTree(workspace, path).catch((e) => {
      listings.delete(key);
      throw e;
    });
    listings.set(key, found);
  }
  return found;
}

function baseName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** The repositories in the workspace's top level, as `owner/name` or folder names. */
export async function workspaceRepos(workspace: string): Promise<string[]> {
  const top = await listFolder(workspace);
  return top.filter((e) => e.repo).map((e) => e.github ?? e.name);
}

export interface Pick {
  path: string;
  label: string;
}

interface FolderProps {
  workspace: string;
  path?: string;
  /** Worktrees shown at the top of this level (a repository's own folder). */
  worktrees?: string[];
  depth: number;
  selected: Map<string, Pick>;
  toggle: (pick: Pick) => void;
  focus: (picks: Pick[]) => void;
}

function FolderPanel({ workspace, path, worktrees, depth, selected, toggle, focus }: FolderProps) {
  const [entries, setEntries] = useState<ProjectEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<ProjectEntry | null>(null);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    let live = true;
    listFolder(workspace, path)
      .then((found) => {
        if (!live) return;
        const extra: ProjectEntry[] = (worktrees ?? []).map((wt) => ({
          name: baseName(wt), path: wt, repo: true, github: null, has_children: true, worktrees: [],
        }));
        setEntries([...extra, ...found]);
      })
      .catch((e) => live && setError(String(e)));
    return () => {
      live = false;
      window.clearTimeout(timer.current);
    };
  }, [workspace, path, worktrees]);

  const hover = (entry: ProjectEntry) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setOpen(entry.has_children ? entry : null), EXPAND_DELAY);
  };

  const label = (e: ProjectEntry) => e.github ?? e.name;
  const isWorktree = (e: ProjectEntry) => worktrees?.includes(e.path) ?? false;

  return (
    <div className="folder-panel" style={{ ["--depth" as string]: depth }} onMouseLeave={() => window.clearTimeout(timer.current)}>
      <div className="folder-panel-head">{path ? baseName(path) : "Projects"}</div>
      <ul className="folder-list" role="menu">
        {!entries && !error && <li className="folder-note">Loading…</li>}
        {error && <li className="folder-note error">{error}</li>}
        {entries?.length === 0 && <li className="folder-note">No folders here</li>}
        {entries?.map((e, i) => {
          const picked = selected.has(e.path);
          return (
            <li
              key={e.path}
              role="menuitem"
              tabIndex={-1}
              className={`folder-row${open?.path === e.path ? " open" : ""}${picked ? " picked" : ""}${e.repo ? " repo" : ""}`}
              style={{ ["--i" as string]: Math.min(i, 12) }}
              onMouseEnter={() => hover(e)}
              onClick={(ev) => {
                const pick = { path: e.path, label: label(e) };
                // Cmd/Ctrl/Shift-click adds to the selection; a plain click focuses this one.
                if (ev.metaKey || ev.ctrlKey || ev.shiftKey || selected.size > 0) toggle(pick);
                else focus([pick]);
              }}
              title={`${e.path}${e.github ? `\nGitHub: ${e.github}` : ""}\nClick to focus the council here; tick or ⌘/Ctrl-click to choose several.`}
            >
              <input
                type="checkbox"
                className="folder-check"
                checked={picked}
                aria-label={`Choose ${e.name}`}
                onClick={(ev) => ev.stopPropagation()}
                onChange={() => toggle({ path: e.path, label: label(e) })}
              />
              <span className={`folder-icon${e.repo ? " repo" : ""}`} aria-hidden>{e.repo ? "◆" : "▣"}</span>
              <span className="folder-name">{e.name}</span>
              {isWorktree(e) && <span className="folder-tag">worktree</span>}
              {e.github && <span className="folder-tag gh">GitHub</span>}
              {!!e.worktrees.length && <span className="folder-tag">+{e.worktrees.length}</span>}
              {e.has_children && (
                <button
                  type="button"
                  className="folder-chevron"
                  aria-label={`Open ${e.name}`}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    setOpen(open?.path === e.path ? null : e);
                  }}
                >
                  ‹
                </button>
              )}
            </li>
          );
        })}
      </ul>
      {open && (
        <div className="folder-cascade" key={open.path}>
          <FolderPanel
            workspace={workspace}
            path={open.path}
            worktrees={open.worktrees.length ? open.worktrees : undefined}
            depth={depth + 1}
            selected={selected}
            toggle={toggle}
            focus={focus}
          />
        </div>
      )}
    </div>
  );
}

export interface UpdateMenuProps {
  children: ReactNode;
  workspace: string | null;
  /** False with no conversation or no council members: nothing could receive the request. */
  canAsk: boolean;
  onFocusProjects: (picks: Pick[]) => void;
  onRequestConsiliumUpdate: () => void;
  onUpdateAll: () => void;
}

export function UpdateMenu({ children, workspace, canAsk, onFocusProjects, onRequestConsiliumUpdate, onUpdateAll }: UpdateMenuProps) {
  const [open, setOpen] = useState(false);
  const [projects, setProjects] = useState(false);
  const [selected, setSelected] = useState<Map<string, Pick>>(new Map());
  const openTimer = useRef<number | undefined>(undefined);
  const closeTimer = useRef<number | undefined>(undefined);
  const root = useRef<HTMLDivElement>(null);

  const close = useCallback(() => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    setOpen(false);
    setProjects(false);
  }, []);

  const enter = () => {
    window.clearTimeout(closeTimer.current);
    window.clearTimeout(openTimer.current);
    openTimer.current = window.setTimeout(() => setOpen(true), OPEN_DELAY);
  };
  const leave = () => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout(close, CLOSE_DELAY);
  };

  useEffect(() => () => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
  }, []);

  // Escape or a click elsewhere closes it.
  useEffect(() => {
    if (!open) return;
    const key = (e: KeyboardEvent) => e.key === "Escape" && close();
    const down = (e: MouseEvent) => !root.current?.contains(e.target as Node) && close();
    window.addEventListener("keydown", key);
    window.addEventListener("mousedown", down);
    return () => {
      window.removeEventListener("keydown", key);
      window.removeEventListener("mousedown", down);
    };
  }, [open, close]);

  const toggle = useCallback((pick: Pick) => {
    setSelected((prev) => {
      const next = new Map(prev);
      if (next.has(pick.path)) next.delete(pick.path);
      else next.set(pick.path, pick);
      return next;
    });
  }, []);

  const focus = useCallback((picks: Pick[]) => {
    if (!picks.length) return;
    onFocusProjects(picks);
    setSelected(new Map());
    close();
  }, [onFocusProjects, close]);

  const act = (fn: () => void) => () => {
    close();
    fn();
  };

  return (
    <div
      ref={root}
      className={`update-menu${open ? " open" : ""}`}
      onMouseEnter={enter}
      onMouseLeave={leave}
      onFocus={enter}
    >
      {children}
      <div className="update-menu-pop" role="menu" aria-hidden={!open}>
        <div
          className={`update-menu-item has-sub${projects ? " open" : ""}`}
          style={{ ["--i" as string]: 0 }}
          role="menuitem"
          tabIndex={open ? 0 : -1}
          aria-disabled={!workspace || !canAsk}
          onMouseEnter={() => workspace && canAsk && setProjects(true)}
          onClick={() => workspace && canAsk && setProjects((p) => !p)}
          onKeyDown={(e) => (e.key === "Enter" || e.key === "ArrowLeft") && workspace && canAsk && setProjects(true)}
          title={workspace ? "Browse the workspace and focus the council on one or more projects" : "Choose a project folder first"}
        >
          <span className="update-menu-glyph" aria-hidden>❖</span>
          <span className="update-menu-text">
            <b>Choose GitHub project</b>
            <small>{selected.size ? `${selected.size} chosen` : "Focus the council on one or several"}</small>
          </span>
          <span className="update-menu-caret" aria-hidden>‹</span>
          {open && projects && workspace && (
            <div className="folder-root" onClick={(e) => e.stopPropagation()}>
              <FolderPanel workspace={workspace} depth={0} selected={selected} toggle={toggle} focus={focus} />
              {selected.size > 0 && (
                <div className="folder-actions">
                  <button type="button" className="btn small" onClick={() => setSelected(new Map())}>Clear</button>
                  <button type="button" className="btn small primary" onClick={() => focus([...selected.values()])}>
                    Focus on {selected.size} project{selected.size === 1 ? "" : "s"}
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
        <button
          type="button"
          className="update-menu-item"
          style={{ ["--i" as string]: 1 }}
          role="menuitem"
          tabIndex={open ? 0 : -1}
          disabled={!canAsk}
          onMouseEnter={() => setProjects(false)}
          onClick={act(onRequestConsiliumUpdate)}
          title="Install a staged Consilium update, or ask the council to find, build and stage the next one"
        >
          <span className="update-menu-glyph" aria-hidden>✦</span>
          <span className="update-menu-text">
            <b>Request Consilium Update</b>
            <small>Find, build and stage the next version</small>
          </span>
        </button>
        <button
          type="button"
          className="update-menu-item"
          style={{ ["--i" as string]: 2 }}
          role="menuitem"
          tabIndex={open ? 0 : -1}
          disabled={!canAsk || !workspace}
          onMouseEnter={() => setProjects(false)}
          onClick={act(onUpdateAll)}
          title="Ask the council to review every GitHub project for updates, bug fixes, performance work and security patches"
        >
          <span className="update-menu-glyph" aria-hidden>✺</span>
          <span className="update-menu-text">
            <b>Update All</b>
            <small>Review every GitHub project</small>
          </span>
        </button>
      </div>
    </div>
  );
}
