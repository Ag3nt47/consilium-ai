// Hover menu for the update button. Hovering the button reveals three options above it; the
// button itself still checks for updates on click. "Choose GitHub project" opens a cascading
// folder browser: hovering a folder opens the next level beside it, like a desktop file picker.
// Clicking a project focuses the council on it; ticking several focuses them together.
// Keyboard: arrows move within a level, Left opens the next level, Right or Escape goes back,
// Enter focuses the council on a project, Space ticks it.
import { useCallback, useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, IN_APP, type ProjectEntry } from "./api";
import { ciDotTitle, makeWorkspaceCiDots } from "./project-ci.mjs";
import type { CiStatus } from "./projects";

const OPEN_DELAY = 90;
export const FOLDER_HOVER_CLOSE_MS = 320;
export const FOLDER_HOVER_OPEN_MS = 140;

/** Folder listings, kept while the menu stays open (hovering re-asks often). Opening the menu
 *  clears them, so a project cloned or created since the last look shows up. */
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

/** GitHub checks for published projects, one batch per folder level, kept two minutes. */
const ciFor = makeWorkspaceCiDots((workspace, want) => api.ciStatusOf(workspace, want));
const accountChecks = new Map<string, Promise<CiStatus>>();

function baseName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

export interface Pick {
  path: string | null;
  label: string;
}

type FolderEntry = ProjectEntry & { remote?: boolean; branch?: string };

interface FolderProps {
  workspace: string | null;
  accountWorkspace?: string | null;
  path?: string;
  /** For a project: its worktrees, which are all this level shows. */
  worktrees?: string[];
  depth: number;
  selected: Map<string, Pick>;
  toggle: (pick: Pick) => void;
  focus: (picks: Pick[]) => void;
  /** Leave this level (Right arrow or Escape): the parent closes it and takes focus back. */
  back: () => void;
  /** Opened from the keyboard: put focus on the first row once it loads. */
  autoFocus: boolean;
}

/** Moves focus among the rows of one level (roving focus). */
function moveFocus(list: HTMLElement | null, key: string) {
  const rows = Array.from(list?.querySelectorAll<HTMLElement>(":scope > li > .folder-row") ?? []);
  if (!rows.length) return;
  const at = rows.indexOf(document.activeElement as HTMLElement);
  const next = key === "Home" ? 0 : key === "End" ? rows.length - 1
    : key === "ArrowDown" ? (at + 1) % rows.length : (at - 1 + rows.length) % rows.length;
  rows[next].focus();
}

function FolderPanel({ workspace, accountWorkspace, path, worktrees, depth, selected, toggle, focus, back, autoFocus }: FolderProps) {
  const [entries, setEntries] = useState<FolderEntry[] | null>(null);
  const [loadingAccount, setLoadingAccount] = useState(depth === 0);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<{ entry: ProjectEntry; byKey: boolean } | null>(null);
  const [ci, setCi] = useState<Map<string, CiStatus>>(new Map());
  const timer = useRef<number | undefined>(undefined);
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    let live = true;
    if (depth === 0) {
      const local: FolderEntry[] = workspace
        ? [{ name: "Workspace folders", path: "", repo: false, github: null, has_children: true, worktrees: [] }]
        : [];
      setEntries(local);
      setLoadingAccount(true);
      setError(null);
      api.githubAccountProjects(accountWorkspace ?? null)
        .then((repositories) => {
          if (!live) return;
          setEntries([...local, ...repositories.map(({ github, path, branch }) => ({
            name: github,
            path: path ?? `https://github.com/${github}`,
            repo: true,
            github,
            branch,
            has_children: false,
            worktrees: [],
            remote: !path,
          }))]);
        })
        .catch((error) => {
          if (!live) return;
          setError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => live && setLoadingAccount(false));
    } else if (worktrees) {
      // A project's level lists only its worktrees, never its source folders.
      setEntries(worktrees.map((wt) => ({ name: baseName(wt), path: wt, repo: true, github: null, has_children: false, worktrees: [] })));
    } else if (workspace) {
      listFolder(workspace, path)
        .then((found) => live && setEntries(found))
        .catch((e) => live && setError(String(e)));
    }
    return () => {
      live = false;
      window.clearTimeout(timer.current);
    };
  }, [depth, workspace, accountWorkspace, path, worktrees]);

  // Status dots: ask GitHub's checks for this level's published projects once it has loaded.
  useEffect(() => {
    const published = entries?.filter((e) => e.github && e.branch === undefined).map((e) => e.path) ?? [];
    if (!workspace || !published.length) return;
    let live = true;
    ciFor(workspace, published).then((found) => live && setCi(found)).catch(() => undefined);
    return () => {
      live = false;
    };
  }, [workspace, entries]);

  useEffect(() => {
    if (autoFocus && entries?.length && !list.current?.contains(document.activeElement)) {
      list.current?.querySelector<HTMLElement>(".folder-row")?.focus();
    }
  }, [autoFocus, entries]);

  const checkAccountProject = (entry: FolderEntry) => {
    if (!entry.github || entry.branch === undefined) return;
    const key = entry.github;
    let check = accountChecks.get(key);
    if (!check) {
      check = api.githubProjectCi(key, entry.branch);
      accountChecks.set(key, check);
    }
    void check.then((status) => setCi((prev) => new Map(prev).set(entry.path, status))).catch(() => {
      if (accountChecks.get(key) === check) accountChecks.delete(key);
    });
  };

  const hover = (entry: FolderEntry) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      setOpen(entry.has_children ? { entry, byKey: false } : null);
      checkAccountProject(entry);
    }, FOLDER_HOVER_OPEN_MS);
  };

  const label = (e: ProjectEntry) => e.github ?? e.name;
  const pickOf = (e: FolderEntry) => ({ path: e.remote ? null : e.path, label: label(e) });
  // Activating a plain folder opens it. Repository rows focus the council.
  const expand = (e: ProjectEntry, byKey: boolean) => {
    if (e.has_children) setOpen({ entry: e, byKey });
  };
  const choose = (e: FolderEntry, add: boolean, byKey: boolean) => {
    if (!e.repo) expand(e, byKey);
    else if (add) toggle(pickOf(e));
    else focus([pickOf(e)]);
  };
  const closeChild = () => {
    const path = open?.entry.path;
    setOpen(null);
    list.current?.querySelector<HTMLElement>(`.folder-row[data-path="${CSS.escape(path ?? "")}"]`)?.focus();
  };

  const onKey = (ev: ReactKeyboardEvent, e: FolderEntry) => {
    switch (ev.key) {
      case "ArrowDown": case "ArrowUp": case "Home": case "End":
        moveFocus(list.current, ev.key);
        break;
      case "ArrowLeft":
        expand(e, true);
        break;
      case "ArrowRight": case "Escape":
        back();
        break;
      case "Enter":
        choose(e, false, true);
        break;
      case " ":
        choose(e, true, true);
        break;
      default:
        return;
    }
    ev.preventDefault();
    ev.stopPropagation();
  };

  return (
    <div className="folder-panel" style={{ ["--depth" as string]: depth }} onMouseLeave={() => window.clearTimeout(timer.current)}>
      <div className="folder-panel-head" id={`folder-head-${depth}`}>{depth === 0 ? "GitHub repositories" : path ? baseName(path) : "Workspace folders"}</div>
      <ul className="folder-list" role="menu" aria-labelledby={`folder-head-${depth}`} ref={list}>
        {(!entries || loadingAccount) && !error && <li className="folder-note" role="none">Loading…</li>}
        {error && <li className="folder-note error" role="alert">{error}</li>}
        {entries && !error && !loadingAccount && (depth === 0 ? !entries.some((entry) => entry.github) : entries.length === 0) && (
          <li className="folder-note" role="none">{depth === 0 ? "No repositories found" : "No folders here"}</li>
        )}
        {entries?.map((e, i) => {
          const picked = e.repo && selected.has(pickOf(e).path ?? label(e));
          const expanded = open?.entry.path === e.path;
          return (
            <li key={e.path} role="none">
              <div
                role={e.repo ? "menuitemcheckbox" : "menuitem"}
                aria-checked={e.repo ? picked : undefined}
                aria-haspopup={e.has_children ? "menu" : undefined}
                aria-expanded={e.has_children ? expanded : undefined}
                tabIndex={i === 0 ? 0 : -1}
                data-path={e.path}
                className={`folder-row${expanded ? " open" : ""}${picked ? " picked" : ""}${e.repo ? " repo" : ""}`}
                style={{ ["--i" as string]: Math.min(i, 12) }}
                onMouseEnter={() => hover(e)}
                onFocus={() => checkAccountProject(e)}
                onKeyDown={(ev) => onKey(ev, e)}
                onClick={(ev) => {
                  // On a project, a click on the tick box or Cmd/Ctrl/Shift-click adds to the
                  // selection and a plain click focuses the council on it. A folder just opens.
                  const dot = (ev.target as HTMLElement).closest(".folder-ci");
                  const run = ci.get(e.path)?.url;
                  if (dot && run) {
                    ev.stopPropagation();
                    if (IN_APP) void openUrl(run);
                    return;
                  }
                  const onBox = (ev.target as HTMLElement).closest(".folder-check");
                  const onChevron = (ev.target as HTMLElement).closest(".folder-chevron");
                  if (onChevron && e.has_children) setOpen(expanded ? null : { entry: e, byKey: false });
                  else choose(e, Boolean(onBox) || ev.metaKey || ev.ctrlKey || ev.shiftKey, false);
                }}
                title={e.repo
                  ? `${e.path}${e.github ? `\nGitHub: ${e.github}` : ""}${ci.get(e.path) ? `\n${ciDotTitle(ci.get(e.path)!).split("\n")[0]}` : ""}\nClick or Enter to focus the council here; tick, Space or ⌘/Ctrl-click to choose several.`
                  : `${e.path || workspace || e.name}\nClick, Enter or hover to open this folder.`}
              >
                {e.repo
                  ? <span className={`folder-check${picked ? " on" : ""}`} aria-hidden>{picked ? "✓" : ""}</span>
                  : <span className="folder-check none" aria-hidden />}
                <span className={`folder-icon${e.repo ? " repo" : ""}`} aria-hidden>{e.repo ? "◆" : "▣"}</span>
                <span className="folder-name">{e.name}</span>
                {worktrees && <span className="folder-tag">worktree</span>}
                {e.remote && <span className="folder-tag gh">GitHub only</span>}
                {!e.remote && e.github && depth !== 0 && <span className="folder-tag gh">GitHub</span>}
                {!!e.worktrees.length && <span className="folder-tag">+{e.worktrees.length}</span>}
                {e.github && <CiDot status={ci.get(e.path)} onDemand={e.branch !== undefined} />}
                {e.has_children && <span className="folder-chevron" aria-hidden>‹</span>}
              </div>
            </li>
          );
        })}
      </ul>
      {open && (
        <div className="folder-cascade" key={open.entry.path}>
          <FolderPanel
            workspace={workspace}
            path={open.entry.path || undefined}
            worktrees={open.entry.repo ? open.entry.worktrees : undefined}
            depth={depth + 1}
            selected={selected}
            toggle={toggle}
            focus={focus}
            back={closeChild}
            autoFocus={open.byKey}
          />
        </div>
      )}
    </div>
  );
}

/** GitHub checks light at the right of a published project: green passing, red failing, amber
 *  running, grey while unknown. Its tooltip names the commit and any failed jobs. */
function CiDot({ status, onDemand = false }: { status?: CiStatus; onDemand?: boolean }) {
  const state = status?.state ?? "loading";
  const word = { pass: "passing", fail: "failing", running: "running", none: "no checks", error: "unknown", loading: "loading" }[state];
  return (
    <span
      className={`folder-ci ci-${state}`}
      title={status ? ciDotTitle(status) : onDemand ? "Hover or focus to check GitHub" : "Reading GitHub checks…"}
      role="img"
      aria-label={`GitHub checks ${word}`}
    />
  );
}

export interface UpdateMenuProps {
  children: ReactNode;
  workspace: string | null;
  accountWorkspace: string | null;
  /** False with no conversation or no council members: nothing could receive the request. */
  canAsk: boolean;
  /** Resolves once the council has the message; a rejection is shown in the menu. */
  onFocusProjects: (picks: Pick[]) => Promise<void>;
  onRequestConsiliumUpdate: () => void;
  onUpdateAll: () => Promise<void>;
}

export function UpdateMenu({ children, workspace, accountWorkspace, canAsk, onFocusProjects, onRequestConsiliumUpdate, onUpdateAll }: UpdateMenuProps) {
  const [open, setOpen] = useState(false);
  const [projects, setProjects] = useState<false | "hover" | "key">(false);
  const [selected, setSelected] = useState<Map<string, Pick>>(new Map());
  const [busy, setBusy] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const openTimer = useRef<number | undefined>(undefined);
  const closeTimer = useRef<number | undefined>(undefined);
  const root = useRef<HTMLDivElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const chooser = useRef<HTMLButtonElement>(null);
  const busyRef = useRef(false);

  const close = useCallback((refocus = false) => {
    if (busyRef.current) return; // stays open until the request is delivered or fails
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    setOpen(false);
    setProjects(false);
    setFailure(null);
    if (refocus) root.current?.querySelector<HTMLElement>(":scope > :first-child button, :scope > button")?.focus();
  }, []);

  const enter = () => {
    window.clearTimeout(closeTimer.current);
    window.clearTimeout(openTimer.current);
    openTimer.current = window.setTimeout(() => setOpen(true), OPEN_DELAY);
  };

  // Every time the menu opens, re-read the folders and GitHub checks instead of reusing the
  // last answers: new clones and fresh check results appear without restarting Consilium.
  useEffect(() => {
    if (!open) return;
    listings.clear();
    ciFor.clear();
    accountChecks.clear();
  }, [open]);
  const leave = () => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
    closeTimer.current = window.setTimeout(() => close(), FOLDER_HOVER_CLOSE_MS);
  };

  useEffect(() => () => {
    window.clearTimeout(openTimer.current);
    window.clearTimeout(closeTimer.current);
  }, []);

  // Escape (outside the folder browser, which handles its own) or a click elsewhere closes it.
  useEffect(() => {
    if (!open) return;
    const key = (e: KeyboardEvent) => e.key === "Escape" && close(root.current?.contains(document.activeElement) ?? false);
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
      const key = pick.path ?? pick.label;
      if (next.has(key)) next.delete(key);
      else next.set(key, pick);
      return next;
    });
  }, []);

  /** Runs a council request with the menu held open and busy; closes only once it's delivered. */
  const run = useCallback(async (label: string, fn: () => Promise<void>, after?: () => void) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(label);
    setFailure(null);
    try {
      await fn();
      after?.();
      busyRef.current = false;
      setBusy(null);
      close(true);
    } catch (e) {
      busyRef.current = false;
      setBusy(null);
      setFailure(String(e instanceof Error ? e.message : e));
    }
  }, [close]);

  const focus = useCallback((picks: Pick[]) => {
    if (!picks.length) return;
    void run(picks.length === 1 ? `Focusing on ${picks[0].label}…` : `Focusing on ${picks.length} projects…`,
      () => onFocusProjects(picks), () => setSelected(new Map()));
  }, [onFocusProjects, run]);

  const chooserEnabled = canAsk && !busy;
  const leaveProjects = () => {
    setProjects(false);
    chooser.current?.focus();
  };

  // Arrow keys move among the three options.
  const onMenuKey = (e: ReactKeyboardEvent) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    const items = Array.from(pop.current?.querySelectorAll<HTMLElement>(":scope > .update-menu-item:not(:disabled)") ?? []);
    if (!items.length || !items.includes(document.activeElement as HTMLElement)) return;
    const at = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1
      : e.key === "ArrowDown" ? (at + 1) % items.length : (at - 1 + items.length) % items.length;
    items[next].focus();
    e.preventDefault();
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
      <div className="update-menu-pop" role="menu" aria-label="Update options" aria-hidden={!open} aria-busy={Boolean(busy)} ref={pop} onKeyDown={onMenuKey}>
        <button
          type="button"
          ref={chooser}
          className={`update-menu-item has-sub${projects ? " open" : ""}`}
          style={{ ["--i" as string]: 0 }}
          role="menuitem"
          aria-haspopup="menu"
          aria-expanded={Boolean(projects)}
          tabIndex={open ? 0 : -1}
          disabled={!chooserEnabled}
          onMouseEnter={() => chooserEnabled && setProjects((p) => p || "hover")}
          onClick={() => chooserEnabled && setProjects((p) => (p ? false : "key"))}
          onKeyDown={(e) => {
            if (chooserEnabled && e.key === "ArrowLeft") {
              setProjects("key");
              e.preventDefault();
            }
          }}
          title="Browse your GitHub repositories and focus the council on one or more projects"
        >
          <span className="update-menu-glyph" aria-hidden>❖</span>
          <span className="update-menu-text">
            <b>Choose GitHub project</b>
            <small>{selected.size ? `${selected.size} chosen` : "Focus the council on one or several"}</small>
          </span>
          <span className="update-menu-caret" aria-hidden>‹</span>
        </button>
        <button
          type="button"
          className="update-menu-item"
          style={{ ["--i" as string]: 1 }}
          role="menuitem"
          tabIndex={open ? 0 : -1}
          disabled={!canAsk || Boolean(busy)}
          onMouseEnter={() => setProjects(false)}
          onClick={() => {
            close();
            onRequestConsiliumUpdate();
          }}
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
          disabled={!canAsk || Boolean(busy)}
          onMouseEnter={() => setProjects(false)}
          onClick={() => void run("Listing GitHub projects…", onUpdateAll)}
          title="Ask the council to review every GitHub project for updates, bug fixes, performance work and security patches"
        >
          <span className="update-menu-glyph" aria-hidden>✺</span>
          <span className="update-menu-text">
            <b>Update All</b>
            <small>Review every GitHub project</small>
          </span>
        </button>
        {(busy || failure) && (
          <div className={`update-menu-status${failure ? " error" : ""}`} role={failure ? "alert" : "status"}>
            {busy ?? failure}
          </div>
        )}
        {open && projects && (
          <div className="folder-root">
            <FolderPanel workspace={workspace} accountWorkspace={accountWorkspace} depth={0} selected={selected} toggle={toggle} focus={focus} back={leaveProjects} autoFocus={projects === "key"} />
            {selected.size > 0 && (
              <div className="folder-actions">
                <button type="button" className="btn small" onClick={() => setSelected(new Map())}>Clear</button>
                <button type="button" className="btn small primary" disabled={Boolean(busy)} onClick={() => focus([...selected.values()])}>
                  Focus on {selected.size} project{selected.size === 1 ? "" : "s"}
                </button>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
