import { useCallback, useEffect, useRef, useState } from "react";
import { api, type ProjectFolder } from "./api";
import { UpdateEmblem } from "./updateemblem";
import type { UpdateControl } from "./update-control.mjs";

type Props = {
  control: UpdateControl;
  version?: string | null;
  disabled: boolean;
  busy: boolean;
  onPrimary: () => void;
  onRequestConsiliumUpdate: () => void;
  onReviewProjects: (projects: ProjectFolder[]) => void;
  onUpdateAll: () => void;
};

const CLOSE_DELAY_MS = 260;

/**
 * A hover-first, keyboard-accessible action orbit around the normal update button. The ordinary
 * button remains an ordinary click target; the extra actions unfold above it, and the project
 * browser grows left in lazy columns as folders are hovered or focused.
 */
export function UpdateOrbit({
  control,
  version,
  disabled,
  busy,
  onPrimary,
  onRequestConsiliumUpdate,
  onReviewProjects,
  onUpdateAll,
}: Props) {
  const root = useRef<HTMLDivElement>(null);
  const closeTimer = useRef<number | null>(null);
  const requests = useRef(0);
  const returningFocus = useRef(false);
  const [open, setOpen] = useState(false);
  const [browserOpen, setBrowserOpen] = useState(false);
  const [columns, setColumns] = useState<ProjectFolder[][]>([]);
  const [trail, setTrail] = useState<string[]>([]);
  const [selected, setSelected] = useState<Map<string, ProjectFolder>>(() => new Map());
  const [loadingDepth, setLoadingDepth] = useState<number | null>(null);
  const [browserError, setBrowserError] = useState<string | null>(null);

  const cancelClose = useCallback(() => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current);
    closeTimer.current = null;
  }, []);

  const show = useCallback(() => {
    cancelClose();
    setOpen(true);
  }, [cancelClose]);

  const hideSoon = useCallback(() => {
    cancelClose();
    closeTimer.current = window.setTimeout(() => {
      setOpen(false);
      setBrowserOpen(false);
    }, CLOSE_DELAY_MS);
  }, [cancelClose]);

  useEffect(() => () => cancelClose(), [cancelClose]);

  useEffect(() => {
    if (!open) return;
    const keydown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      // Focus normally opens the orbit. Suppress that one focus event while Escape returns to the
      // primary button, then restore the ordinary focus behavior in the next microtask.
      returningFocus.current = true;
      root.current?.querySelector<HTMLButtonElement>(".update-control")?.focus();
      setOpen(false);
      setBrowserOpen(false);
      queueMicrotask(() => { returningFocus.current = false; });
    };
    const pointerdown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) {
        setOpen(false);
        setBrowserOpen(false);
      }
    };
    window.addEventListener("keydown", keydown);
    window.addEventListener("pointerdown", pointerdown);
    return () => {
      window.removeEventListener("keydown", keydown);
      window.removeEventListener("pointerdown", pointerdown);
    };
  }, [open]);

  const loadRoots = useCallback(async () => {
    if (columns.length || loadingDepth !== null) return;
    const request = ++requests.current;
    setLoadingDepth(0);
    setBrowserError(null);
    try {
      const roots = await api.projectBrowserRoots();
      if (request === requests.current) setColumns([roots]);
    } catch (error) {
      if (request === requests.current) setBrowserError(`Couldn't list projects: ${error}`);
    } finally {
      if (request === requests.current) setLoadingDepth(null);
    }
  }, [columns.length, loadingDepth]);

  function revealBrowser() {
    show();
    setBrowserOpen(true);
    void loadRoots();
  }

  async function expand(entry: ProjectFolder, depth: number) {
    setTrail((before) => [...before.slice(0, depth), entry.path]);
    setColumns((before) => before.slice(0, depth + 1));
    if (!entry.has_children) return;
    const request = ++requests.current;
    setLoadingDepth(depth + 1);
    setBrowserError(null);
    try {
      const children = await api.projectBrowserEntries(entry.path);
      if (request !== requests.current) return;
      setColumns((before) => {
        const next = before.slice(0, depth + 1);
        next[depth + 1] = children;
        return next;
      });
    } catch (error) {
      if (request === requests.current) setBrowserError(`Couldn't open ${entry.name}: ${error}`);
    } finally {
      if (request === requests.current) setLoadingDepth(null);
    }
  }

  function toggle(entry: ProjectFolder) {
    if (!entry.is_repo || !entry.github_remote) return;
    setSelected((before) => {
      const next = new Map(before);
      if (next.has(entry.path)) next.delete(entry.path);
      else next.set(entry.path, entry);
      return next;
    });
  }

  const chosen = [...selected.values()];

  return (
    <div
      ref={root}
      className={`update-orbit${open ? " is-open" : ""}${browserOpen ? " has-browser" : ""}`}
      onPointerEnter={show}
      onPointerLeave={hideSoon}
      onFocusCapture={() => { if (!returningFocus.current) show(); }}
      onBlurCapture={(event) => {
        if (!root.current?.contains(event.relatedTarget as Node | null)) hideSoon();
      }}
    >
      <button
        type="button"
        className={`btn small update-control update-control-${control.tone}`}
        disabled={disabled}
        onClick={onPrimary}
        onKeyDown={(event) => {
          if (event.key === "ArrowUp" || (event.altKey && event.key === "ArrowDown")) {
            event.preventDefault();
            show();
            root.current?.querySelector<HTMLButtonElement>(".update-orbit-menu button")?.focus();
          }
        }}
        title={`${control.title}. Hover or focus for project update options.`}
        aria-haspopup="menu"
        aria-expanded={open}
      >
        <UpdateEmblem phase={control.emblem} version={version} />
        <span>{control.label}</span>
      </button>

      <div className="update-orbit-menu" role="menu" aria-label="Update options" aria-hidden={!open}>
        <button
          type="button"
          role="menuitem"
          className={`update-orbit-action${browserOpen ? " active" : ""}`}
          onPointerEnter={revealBrowser}
          onFocus={revealBrowser}
          onClick={revealBrowser}
          aria-haspopup="menu"
          aria-expanded={browserOpen}
        >
          <span className="update-orbit-icon" aria-hidden="true">⌘</span>
          <span><strong>Choose GitHub project</strong><small>Select one or several repositories</small></span>
          <span className="update-orbit-chevron" aria-hidden="true">‹</span>
        </button>
        <button
          type="button"
          role="menuitem"
          className="update-orbit-action"
          disabled={busy}
          onPointerEnter={() => setBrowserOpen(false)}
          onFocus={() => setBrowserOpen(false)}
          onClick={() => {
            setOpen(false);
            onRequestConsiliumUpdate();
          }}
        >
          <span className="update-orbit-icon" aria-hidden="true">◆</span>
          <span><strong>Request Consilium Update</strong><small>Build or stage the next app release</small></span>
        </button>
        <button
          type="button"
          role="menuitem"
          className="update-orbit-action update-orbit-all"
          disabled={busy}
          onPointerEnter={() => setBrowserOpen(false)}
          onFocus={() => setBrowserOpen(false)}
          onClick={() => {
            setOpen(false);
            onUpdateAll();
          }}
        >
          <span className="update-orbit-icon" aria-hidden="true">✦</span>
          <span><strong>Update All</strong><small>Review every GitHub project</small></span>
        </button>
      </div>

      {browserOpen && (
        <div className="project-cascade" role="menu" aria-label="Choose GitHub projects">
          <div className="project-cascade-columns">
            {columns.map((entries, depth) => (
              <div className="project-cascade-column" key={`${depth}-${trail[depth - 1] ?? "roots"}`}>
                <div className="project-cascade-title">
                  {depth === 0 ? "Project locations" : (() => {
                    const parts = trail[depth - 1]?.split(/[\\/]/).filter(Boolean) ?? [];
                    return parts[parts.length - 1] || "Folder";
                  })()}
                </div>
                <div className="project-cascade-list">
                  {entries.map((entry) => {
                    const selectable = entry.is_repo && Boolean(entry.github_remote);
                    const checked = selected.has(entry.path);
                    const active = trail[depth] === entry.path;
                    return (
                      <button
                        type="button"
                        role={selectable ? "menuitemcheckbox" : "menuitem"}
                        aria-checked={selectable ? checked : undefined}
                        className={`project-cascade-entry${active ? " active" : ""}${checked ? " selected" : ""}`}
                        key={entry.path}
                        title={entry.github_remote ?? entry.path}
                        onPointerEnter={() => void expand(entry, depth)}
                        onFocus={() => void expand(entry, depth)}
                        onClick={() => selectable ? toggle(entry) : void expand(entry, depth)}
                      >
                        <span className="project-cascade-check" aria-hidden="true">{selectable ? (checked ? "✓" : "○") : ""}</span>
                        <span className="project-cascade-folder" aria-hidden="true">{entry.is_repo ? "◫" : "▱"}</span>
                        <span className="project-cascade-name">{entry.name}</span>
                        {entry.is_repo && !entry.github_remote && <small>local</small>}
                        {entry.has_children && <span className="project-cascade-arrow" aria-hidden="true">‹</span>}
                      </button>
                    );
                  })}
                  {!entries.length && loadingDepth !== depth && <div className="project-cascade-empty">No folders here</div>}
                  {loadingDepth === depth && <div className="project-cascade-empty">Opening…</div>}
                </div>
              </div>
            ))}
          </div>
          {browserError && <div className="project-cascade-error">{browserError}</div>}
          <div className="project-cascade-footer">
            <span>{chosen.length ? `${chosen.length} selected` : "Select GitHub repositories"}</span>
            {chosen.length > 0 && <button type="button" className="link" onClick={() => setSelected(new Map())}>Clear</button>}
            <button
              type="button"
              className="btn small primary"
              disabled={!chosen.length || busy}
              onClick={() => {
                setOpen(false);
                setBrowserOpen(false);
                onReviewProjects(chosen);
              }}
            >
              Focus council
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
