import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api, IN_APP, onProjectWorkspaceSync, type AgentInfo, type ChatEvent, type ProjectWorkspacePreview } from "./api";
import { materialPreviewDocument, type MaterialDocument } from "./materials.mjs";
import { participantColor } from "./chat-highlights.mjs";
import { openScopedWorkspaceFile, reconcileWorkspaceSave, workspacePreviewUrl } from "./project-workspace-actions.mjs";
import WorkspaceMermaid from "./WorkspaceMermaid";
import WorkspaceModel from "./WorkspaceModel";
import WorkspaceModuleRenderer from "./WorkspaceModuleRenderer";
import {
  applyWorkspaceEvents,
  closeWorkspacePane,
  emptyWorkspaceLayout,
  loadWorkspaceLayout,
  moveWorkspacePane,
  observeWorkspaceRevision,
  openWorkspacePane,
  recordWorkspaceRevision,
  resolveWorkspacePane,
  saveWorkspaceLayout,
  visibleWorkspacePanes,
  workspaceOverflowPanes,
  type WorkspaceLayout,
  type WorkspacePane,
} from "./workspace-state.mjs";

type LayoutUpdate = WorkspaceLayout | ((layout: WorkspaceLayout) => WorkspaceLayout);

export function useProjectWorkspace(conversation: string | null, events: ChatEvent[]) {
  const [stored, setStored] = useState<WorkspaceLayout>(emptyWorkspaceLayout);
  const [loadedFor, setLoadedFor] = useState<string | null>(null);

  useLayoutEffect(() => {
    setStored(loadWorkspaceLayout(localStorage, conversation));
    setLoadedFor(conversation);
  }, [conversation]);

  useEffect(() => {
    if (!conversation || loadedFor !== conversation) return;
    const relevant = events.filter((event) => event.conversation === conversation);
    setStored((layout) => applyWorkspaceEvents(layout, relevant));
  }, [conversation, events, loadedFor]);

  useEffect(() => {
    if (!conversation || loadedFor !== conversation) return;
    saveWorkspaceLayout(localStorage, conversation, stored);
  }, [conversation, loadedFor, stored]);

  useEffect(() => {
    if (!conversation || loadedFor !== conversation) return;
    let live = true;
    let unlisten: (() => void) | undefined;
    void onProjectWorkspaceSync((notice) => {
      if (notice.conversation !== conversation) return;
      const title = notice.omitted > 0
        ? `${notice.name} · ${notice.omitted} linked asset${notice.omitted === 1 ? "" : "s"} omitted`
        : notice.name;
      setStored((layout) => recordWorkspaceRevision(
        openWorkspacePane(layout, notice.path, `peer:${notice.computer}`, title),
        notice.path,
        notice.revision,
        `peer:${notice.computer}`,
        Date.now(),
      ));
    }).then((stop) => {
      if (live) unlisten = stop;
      else stop();
    });
    return () => {
      live = false;
      unlisten?.();
    };
  }, [conversation, loadedFor]);

  const layout = loadedFor === conversation ? stored : emptyWorkspaceLayout();
  const update = useCallback((change: LayoutUpdate) => {
    setStored((current) => typeof change === "function" ? change(current) : change);
  }, []);
  return { layout, update };
}

function previewDocument(preview: ProjectWorkspacePreview, content = preview.content): string | null {
  if (preview.kind !== "markdown") return null;
  const material: MaterialDocument = {
    version: 1,
    title: preview.name,
    format: "markdown",
    content,
    height: 640,
    filename: preview.name,
  };
  return materialPreviewDocument(material);
}

const EDITOR_HTML_CSP = "default-src 'none'; img-src consilium-workspace: http://consilium-workspace.localhost data: blob:; style-src consilium-workspace: http://consilium-workspace.localhost 'unsafe-inline'; script-src consilium-workspace: http://consilium-workspace.localhost 'unsafe-inline'; font-src consilium-workspace: http://consilium-workspace.localhost data:; media-src consilium-workspace: http://consilium-workspace.localhost data: blob:; connect-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; form-action 'none'; base-uri consilium-workspace: http://consilium-workspace.localhost";

function escapeAttribute(value: string) {
  return value.replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;");
}

/** Builds the unsaved HTML preview inside a sandbox, retaining only project-local relative assets. */
function htmlEditorDocument(content: string, previewUrl: string) {
  const url = previewUrl.split(/[?#]/, 1)[0] ?? "";
  const base = url.includes("/") ? url.slice(0, url.lastIndexOf("/") + 1) : url;
  const guard = `<meta http-equiv="Content-Security-Policy" content="${EDITOR_HTML_CSP}"><meta name="referrer" content="no-referrer"><base href="${escapeAttribute(base)}">`;
  const lower = content.toLowerCase();
  const head = lower.indexOf("<head");
  const end = head >= 0 ? lower.indexOf(">", head) : -1;
  return end >= 0 ? `${content.slice(0, end + 1)}${guard}${content.slice(end + 1)}` : `${guard}${content}`;
}

function ownerName(id: string, agents: readonly AgentInfo[]) {
  if (id === "human") return "You";
  if (id === "external") return "another app or unreported AI";
  if (id.startsWith("peer:")) return id.slice(5);
  return agents.find((agent) => agent.id === id)?.name ?? id;
}

function changeTime(value: number | null) {
  if (!value) return "";
  const seconds = Math.max(0, Math.floor((Date.now() - value) / 1000));
  if (seconds < 60) return "just now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)}h ago`;
  return new Date(value).toLocaleDateString();
}

function WorkspacePreview({
  conversation,
  root,
  pane,
  eco,
  onResolved,
  onObserved,
  onSaved,
}: {
  conversation: string;
  root: string;
  pane: WorkspacePane;
  eco: boolean;
  onResolved: (requested: string, resolved: string) => void;
  onObserved: (path: string, revision: string, observedAt: number) => void;
  onSaved: (path: string, revision: string, changedAt: number) => void;
}) {
  const [preview, setPreview] = useState<ProjectWorkspacePreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [draft, setDraft] = useState("");
  const [renderedDraft, setRenderedDraft] = useState("");
  const [savedContent, setSavedContent] = useState("");
  const [baseRevision, setBaseRevision] = useState("");
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [conflict, setConflict] = useState<ProjectWorkspacePreview | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [view, setView] = useState<"source" | "split" | "preview" | "compare">("split");
  const dirtyRef = useRef(false);
  const draftRef = useRef("");
  const baseRevisionRef = useRef("");

  useEffect(() => { dirtyRef.current = dirty; }, [dirty]);
  useEffect(() => { baseRevisionRef.current = baseRevision; }, [baseRevision]);
  useEffect(() => {
    const timer = window.setTimeout(() => setRenderedDraft(draft), eco ? 1000 : 220);
    return () => window.clearTimeout(timer);
  }, [draft, eco]);

  useLayoutEffect(() => {
    setPreview(null);
    setError(null);
    setLoading(true);
    setDraft("");
    draftRef.current = "";
    setRenderedDraft("");
    setSavedContent("");
    setBaseRevision("");
    setDirty(false);
    dirtyRef.current = false;
    baseRevisionRef.current = "";
    setSaving(false);
    setConflict(null);
    setNotice(null);
    setView("split");
  }, [conversation, root, pane.path]);

  useEffect(() => {
    let live = true;
    let running = false;
    const refresh = async () => {
      if (running) return;
      running = true;
      try {
        const next = await api.projectWorkspacePreview(conversation, pane.path);
        if (!live) return;
        if (next.path !== pane.path) onResolved(pane.path, next.path);
        onObserved(next.path, next.file_revision, Date.now());
        setPreview((current) => current?.revision === next.revision && current.path === next.path ? current : next);
        if (!dirtyRef.current) {
          setDraft(next.content);
          draftRef.current = next.content;
          setRenderedDraft(next.content);
          setSavedContent(next.content);
          setBaseRevision(next.file_revision);
          baseRevisionRef.current = next.file_revision;
          setConflict(null);
        } else if (baseRevisionRef.current && next.file_revision !== baseRevisionRef.current) {
          setConflict(next);
          setView("compare");
        }
        setError(null);
      } catch (reason) {
        if (live) setError(String(reason));
      } finally {
        running = false;
        if (live) setLoading(false);
      }
    };
    void refresh();
    const timer = window.setInterval(refresh, eco ? 4000 : 1000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [conversation, eco, onObserved, onResolved, pane.path, root]);

  const save = async () => {
    if (!preview || !baseRevision || saving || !dirty) return;
    const submitted = draftRef.current;
    setSaving(true);
    setNotice(null);
    try {
      const result = await api.projectWorkspaceSave(conversation, preview.path, submitted, baseRevision);
      if (result.status === "conflict") {
        setPreview(result.current);
        setConflict(result.current);
        setView("compare");
        setNotice("A newer edit is on disk. Review both versions before choosing what to keep.");
        return;
      }
      const next = result.preview;
      const completion = reconcileWorkspaceSave(draftRef.current, submitted, next.content);
      setPreview(next);
      setSavedContent(next.content);
      setBaseRevision(next.file_revision);
      baseRevisionRef.current = next.file_revision;
      setDraft(completion.draft);
      draftRef.current = completion.draft;
      if (!completion.typedDuringSave) {
        setRenderedDraft(next.content);
      }
      setDirty(completion.dirty);
      dirtyRef.current = completion.dirty;
      setConflict(null);
      setNotice(completion.typedDuringSave ? "Saved the earlier draft; newer typing remains unsaved." : "Saved");
      onSaved(next.path, next.file_revision, Date.now());
    } catch (reason) {
      setNotice(String(reason));
    } finally {
      setSaving(false);
    }
  };

  const useNewer = () => {
    if (!conflict) return;
    setPreview(conflict);
    setDraft(conflict.content);
    draftRef.current = conflict.content;
    setRenderedDraft(conflict.content);
    setSavedContent(conflict.content);
    setBaseRevision(conflict.file_revision);
    baseRevisionRef.current = conflict.file_revision;
    setDirty(false);
    dirtyRef.current = false;
    setConflict(null);
    setNotice("Loaded the newer file; your draft was discarded.");
    setView("split");
  };

  const keepDraftAfterReview = () => {
    if (!conflict) return;
    setPreview(conflict);
    setSavedContent(conflict.content);
    setBaseRevision(conflict.file_revision);
    baseRevisionRef.current = conflict.file_revision;
    setDirty(draft !== conflict.content);
    dirtyRef.current = draft !== conflict.content;
    setConflict(null);
    setNotice("Newer version reviewed. Save will replace it; another intervening edit will conflict again.");
    setView("split");
  };

  const editable = preview?.kind === "html" || preview?.kind === "markdown";
  const protocolPreviewUrl = preview?.url
    ? workspacePreviewUrl(
      IN_APP ? convertFileSrc("", "consilium-workspace") : "consilium-workspace://localhost",
      preview.url,
      preview.revision,
    )
    : "";
  const htmlPreviewUrl = preview?.kind === "html" ? protocolPreviewUrl : "";
  const liveDocument = useMemo(() => {
    if (!preview || !editable) return null;
    return preview.kind === "html"
      ? htmlEditorDocument(renderedDraft, htmlPreviewUrl)
      : previewDocument(preview, renderedDraft);
  }, [editable, htmlPreviewUrl, preview, renderedDraft]);
  if (loading && !preview) return <div className="project-workspace-state">Loading preview…</div>;
  if (error && !preview) {
    return <div className="project-workspace-state project-workspace-error" role="alert">{error}</div>;
  }
  if (!preview) return null;
  if (editable) {
    const words = draft.trim() ? draft.trim().split(/\s+/).length : 0;
    const lines = draft ? draft.split(/\r?\n/).length : 1;
    const showSource = view === "source" || view === "split" || view === "compare";
    const showPreview = view === "preview" || view === "split";
    return (
      <div className="project-workspace-editor" data-kind={preview.kind}>
        <div className="project-workspace-editor-tools" role="toolbar" aria-label={`${preview.name} editor view`}>
          {(["source", "split", "preview"] as const).map((mode) => (
            <button key={mode} type="button" className={view === mode ? "active" : ""} aria-pressed={view === mode}
              onClick={() => setView(mode)}>{mode === "source" ? "Source" : mode === "split" ? "Source + preview" : "Preview"}</button>
          ))}
          <span>{words.toLocaleString()} words · {lines.toLocaleString()} lines</span>
          <span className={dirty ? "workspace-edit-dirty" : "workspace-edit-saved"}>{dirty ? "Unsaved" : "Saved"}</span>
          <button type="button" disabled={!dirty || saving} onClick={() => {
            setDraft(savedContent);
            draftRef.current = savedContent;
            setRenderedDraft(savedContent);
            setDirty(false);
            dirtyRef.current = false;
            setConflict(null);
            setNotice("Reverted your unsaved draft.");
          }}>Revert</button>
          <button type="button" className="workspace-save" disabled={!dirty || saving || Boolean(conflict)} onClick={() => void save()}>
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
        {conflict && (
          <div className="project-workspace-conflict" role="alert">
            <b>Newer file found</b>
            <span>An AI or another app changed this file after you began editing. Nothing was overwritten.</span>
            <button type="button" onClick={useNewer}>Use newer file</button>
            <button type="button" onClick={keepDraftAfterReview}>Keep my reviewed draft</button>
          </div>
        )}
        {error && <div className="project-workspace-stale" role="status">Editor refresh failed: {error}</div>}
        {notice && <div className="project-workspace-edit-notice" role="status">{notice}</div>}
        <div className={`project-workspace-editor-body mode-${view}`}>
          {showSource && (
            <label className="project-workspace-source">
              <span>{view === "compare" ? "Your draft" : preview.kind === "html" ? "HTML source" : "Book / Markdown"}</span>
              <textarea
                value={draft}
                spellCheck={preview.kind === "markdown"}
                aria-label={`Edit ${preview.name}`}
                onChange={(event) => {
                  const next = event.currentTarget.value;
                  setDraft(next);
                  draftRef.current = next;
                  const changed = next !== savedContent;
                  setDirty(changed);
                  dirtyRef.current = changed;
                  setNotice(null);
                }}
                onKeyDown={(event) => {
                  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
                    event.preventDefault();
                    void save();
                  }
                }}
              />
            </label>
          )}
          {view === "compare" && conflict && (
            <section className="project-workspace-newer" aria-label="Newer file on disk">
              <span>Newer file on disk</span>
              <pre><code>{conflict.content}</code></pre>
            </section>
          )}
          {showPreview && liveDocument && (
            <iframe
              key={`${preview.path}:${preview.kind}`}
              name={preview.kind === "html" ? "consilium-project-workspace-preview" : undefined}
              title={`Unsaved ${preview.kind} preview: ${preview.name}`}
              sandbox={preview.kind === "html" ? "allow-scripts" : ""}
              referrerPolicy="no-referrer"
              srcDoc={liveDocument}
            />
          )}
        </div>
      </div>
    );
  }
  return (
    <div className="project-workspace-preview" data-kind={preview.kind}>
      {error && <div className="project-workspace-stale" role="status">Preview refresh failed: {error}</div>}
      {preview.kind === "html" && preview.url && (
        <iframe
          key={preview.revision}
          name="consilium-project-workspace-preview"
          title={`Live project preview: ${preview.name}`}
          sandbox="allow-scripts"
          referrerPolicy="no-referrer"
          src={protocolPreviewUrl}
        />
      )}
      {(preview.kind === "image" || preview.kind === "svg") && (
        <div className="project-workspace-image"><img src={preview.content} alt={preview.name} /></div>
      )}
      {preview.kind === "mermaid" && <WorkspaceMermaid source={preview.content} eco={eco} />}
      {preview.kind === "model" && <WorkspaceModel preview={preview} url={protocolPreviewUrl} eco={eco} />}
      {(preview.kind === "step" || preview.kind === "module") && <WorkspaceModuleRenderer preview={preview} url={protocolPreviewUrl} />}
      {preview.kind === "code" && <pre><code>{preview.content}</code></pre>}
    </div>
  );
}

function PaneCard({
  conversation,
  root,
  pane,
  layout,
  agents,
  eco,
  hidden,
  update,
}: {
  conversation: string;
  root: string;
  pane: WorkspacePane;
  layout: WorkspaceLayout;
  agents: readonly AgentInfo[];
  eco: boolean;
  hidden: boolean;
  update: (change: LayoutUpdate) => void;
}) {
  const selected = layout.selected === pane.path;
  const maximized = layout.maximized === pane.path;
  const [sharing, setSharing] = useState(false);
  const [shareNotice, setShareNotice] = useState<string | null>(null);
  const resolve = useCallback((requested: string, resolved: string) => {
    update((current) => resolveWorkspacePane(current, requested, resolved));
  }, [update]);
  const observe = useCallback((path: string, revision: string, observedAt: number) => {
    update((current) => observeWorkspaceRevision(current, path, revision, observedAt));
  }, [update]);
  const saved = useCallback((path: string, revision: string, changedAt: number) => {
    update((current) => recordWorkspaceRevision(current, path, revision, "human", changedAt));
  }, [update]);
  return (
    <article
      hidden={hidden}
      className={`project-workspace-pane${selected ? " selected" : ""}${maximized ? " maximized" : ""}`}
      onPointerDown={() => update((current) => ({ ...current, selected: pane.path }))}
    >
      <header>
        <div className="project-workspace-pane-title" title={pane.path}>
          <b>{pane.title || pane.path.split("/").pop()}</b>
          <small>{pane.path}</small>
          {pane.lastActor && (
            <small className="project-workspace-change" title={pane.lastChangedAt ? new Date(pane.lastChangedAt).toLocaleString() : undefined}>
              Changed by {ownerName(pane.lastActor, agents)} {changeTime(pane.lastChangedAt)}
            </small>
          )}
          {shareNotice && <small className="project-workspace-change" role="status">{shareNotice}</small>}
        </div>
        <div className="project-workspace-owners" aria-label="Pane collaborators">
          {pane.owners.map((owner) => (
            <span key={owner} style={{ "--pane-owner": participantColor(owner, agents) } as CSSProperties}>
              {ownerName(owner, agents)}
            </span>
          ))}
          {pane.owners.length > 1 && <em>shared</em>}
        </div>
        <div className="project-workspace-pane-actions">
          {!pane.path.startsWith("@linked/") && (
            <button type="button" className="link" disabled={sharing}
              title="Share this bounded file bundle with linked computers"
              aria-label={`Share ${pane.path} with linked computers`}
              onClick={(event) => {
                event.stopPropagation();
                setSharing(true);
                setShareNotice(null);
                void api.projectWorkspaceShare(conversation, pane.path).then((count) => {
                  setShareNotice(count > 0
                    ? `Shared with ${count} linked computer${count === 1 ? "" : "s"}`
                    : "No linked computer needed this revision");
                }).catch((reason) => setShareNotice(String(reason))).finally(() => setSharing(false));
              }}>{sharing ? "Sharing…" : "Share"}</button>
          )}
          <button type="button" className="link" title="Move pane left" aria-label={`Move ${pane.path} left`}
            onClick={(event) => { event.stopPropagation(); update((current) => moveWorkspacePane(current, pane.path, -1)); }}>←</button>
          <button type="button" className="link" title="Move pane right" aria-label={`Move ${pane.path} right`}
            onClick={(event) => { event.stopPropagation(); update((current) => moveWorkspacePane(current, pane.path, 1)); }}>→</button>
          <button type="button" className="link" title={maximized ? "Restore tiled panes" : "Maximize this pane"}
            aria-label={maximized ? `Restore ${pane.path}` : `Maximize ${pane.path}`}
            onClick={(event) => {
              event.stopPropagation();
              update((current) => ({ ...current, selected: pane.path, maximized: maximized ? null : pane.path }));
            }}>{maximized ? "▦" : "□"}</button>
          <button type="button" className="link danger-link" title="Close this pane; keep its file"
            aria-label={`Close ${pane.path}`}
            onClick={(event) => { event.stopPropagation(); update((current) => closeWorkspacePane(current, pane.path)); }}>×</button>
        </div>
      </header>
      <WorkspacePreview
        conversation={conversation}
        root={root}
        pane={pane}
        eco={eco}
        onResolved={resolve}
        onObserved={observe}
        onSaved={saved}
      />
    </article>
  );
}

export function ProjectWorkspacePanel({
  conversation,
  root,
  layout,
  agents,
  eco,
  hidden,
  update,
  openFile,
}: {
  conversation: string;
  root: string;
  layout: WorkspaceLayout;
  agents: readonly AgentInfo[];
  eco: boolean;
  hidden: boolean;
  update: (change: LayoutUpdate) => void;
  openFile: () => void;
}) {
  const visible = visibleWorkspacePanes(layout);
  const visiblePaths = new Set(visible.map((pane) => pane.path));
  const overflow = workspaceOverflowPanes(layout);
  return (
    <section className="project-workspace" aria-label="Project Workspace" hidden={hidden}>
      <header className="project-workspace-head">
        <div>
          <strong>Project Workspace</strong>
          <small title={root}>{root.split(/[\\/]/).filter(Boolean).pop()}</small>
        </div>
        <span className="project-workspace-live"><i /> {eco ? "Eco live" : "Live"}</span>
        <button type="button" className="btn small-btn" onClick={openFile}>Open file</button>
        <button type="button" className="btn small-btn" onClick={() => update((current) => ({ ...current, chatOnly: true }))}>
          Chat full width
        </button>
      </header>
      {overflow.length > 0 && (
        <div className="project-workspace-tabs" role="tablist" aria-label="Additional workspace panes">
          {overflow.map((pane) => (
            <button key={pane.path} type="button" role="tab" aria-selected={visible.some((item) => item.path === pane.path)}
              onClick={() => update((current) => ({ ...current, selected: pane.path, maximized: null }))}>
              {pane.title || pane.path.split("/").pop()}
            </button>
          ))}
        </div>
      )}
      <div className={`project-workspace-grid tiles-${visible.length}`}>
        {layout.panes.map((pane) => (
          <PaneCard key={`${root}\u0000${pane.path}`} conversation={conversation} root={root} pane={pane} layout={layout} agents={agents} eco={eco} hidden={!visiblePaths.has(pane.path)} update={update} />
        ))}
      </div>
    </section>
  );
}

export function createProjectWorkspaceActions({
  conversation,
  root,
  update,
  onError,
  isCurrent,
}: {
  conversation: string | null;
  root: string | null;
  update: (change: LayoutUpdate) => void;
  onError: (message: string | null) => void;
  isCurrent: (conversation: string, root: string) => boolean;
}) {
  return async () => {
    if (!conversation || !root) return;
    try {
      const catalog = await api.modulesCatalog().catch(() => null);
      const moduleExtensions = catalog?.modules.flatMap((module) => module.renderers.flatMap((renderer) => renderer.extensions)) ?? [];
      const result = await openScopedWorkspaceFile({
        conversation,
        root,
        pick: (workspace) => api.pickWorkspaceFile(workspace, moduleExtensions),
        preview: api.projectWorkspacePreview,
        isCurrent,
        commit: (preview) => update((current) => openWorkspacePane(current, preview.path, "human", preview.name)),
      });
      if (result !== "stale") onError(null);
    } catch (reason) {
      if (isCurrent(conversation, root)) onError(String(reason));
    }
  };
}
