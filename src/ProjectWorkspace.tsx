import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { BridgedFrame } from "./WindowBridge";
import { PREVIEW_SCHEME_KEY, PREVIEW_SCHEME_LABELS, nextPreviewScheme, previewColorScheme, readPreviewScheme, type PreviewScheme } from "./preview-scheme.mjs";
import { api, IN_APP, onProjectWorkspaceSync, type AgentInfo, type ChatEvent, type ProjectWorkspacePreview } from "./api";
import { materialPreviewDocument, type MaterialDocument } from "./materials.mjs";
import { participantColor } from "./chat-highlights.mjs";
import { completeScopedWorkspaceSave, openScopedWorkspaceFile, reconcileWorkspaceSave, stageScopedWorkspaceDraft, workspacePreviewUrl } from "./project-workspace-actions.mjs";
import WorkspaceAddressPane from "./WorkspaceAddressPane";
import WorkspaceModel from "./WorkspaceModel";
import WorkspaceModuleRenderer from "./WorkspaceModuleRenderer";
import {
  applyWorkspaceEvents,
  closeWorkspacePane,
  emptyWorkspaceLayout,
  loadWorkspaceLayout,
  moveWorkspacePane,
  observeWorkspaceRevision,
  linkedPaneMissingNotice,
  openLinkedCopy,
  openWorkspacePane,
  recordWorkspaceRevision,
  resolveWorkspacePane,
  saveWorkspaceLayout,
  visibleWorkspacePanes,
  workspaceAddressFromEntry,
  workspaceCardUpdate,
  workspaceOverflowPanes,
  workspacePaneLabel,
  workspaceTarget,
  type WorkspaceLayout,
  type WorkspacePane,
  toggleWorkspace,
} from "./workspace-state.mjs";

const WorkspaceMermaid = lazy(() => import("./WorkspaceMermaid"));

type LayoutUpdate = WorkspaceLayout | ((layout: WorkspaceLayout) => WorkspaceLayout);

export function useProjectWorkspace(conversation: string | null, events: ChatEvent[]) {
  const [stored, setStored] = useState<WorkspaceLayout>(emptyWorkspaceLayout);
  const [loadedFor, setLoadedFor] = useState<string | null>(null);
  const activeConversation = useRef(conversation);

  useLayoutEffect(() => {
    activeConversation.current = conversation;
    setStored(loadWorkspaceLayout(localStorage, conversation));
    setLoadedFor(conversation);
    return () => { activeConversation.current = null; };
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
      if (!live || activeConversation.current !== conversation || notice.conversation !== conversation) return;
      const title = notice.omitted > 0
        ? `${notice.name} · ${notice.omitted} linked asset${notice.omitted === 1 ? "" : "s"} omitted`
        : notice.name;
      setStored((layout) => recordWorkspaceRevision(
        openLinkedCopy(layout, notice.path, `peer:${notice.computer}`, title),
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
  const shown = events[events.length - 1]?.conversation;
  const openCard = useCallback((raw: string, title: string) => {
    // The old chat can still be visible as the next one loads.
    if (!conversation || shown !== conversation || loadedFor !== conversation || activeConversation.current !== conversation) return false;
    const change = workspaceCardUpdate(raw, title);
    if (!change) return false;
    setStored(change);
    return true;
  }, [conversation, loadedFor, shown]);
  return { layout, update, openCard };
}

function previewDocument(preview: ProjectWorkspacePreview, content = preview.content): string | null {
  // HTML is never drawn from its text in the app: desktop HTML always uses the isolated custom
  // protocol, including unsaved drafts. The browser demo runs its own synthetic windows.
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

type HtmlDraftRequest = {
  conversation: string;
  path: string;
  root: string;
  token: string;
  content: string;
};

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
  hidden,
  idle,
  onResolved,
  onObserved,
  onSaved,
}: {
  conversation: string;
  root: string;
  pane: WorkspacePane;
  eco: boolean;
  hidden: boolean;
  /** Nobody can see it: the pane is put away, or the whole workspace is. */
  idle: boolean;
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
  const [htmlDraft, setHtmlDraft] = useState<{ request: HtmlDraftRequest; nonce: string } | null>(null);
  const [htmlDraftError, setHtmlDraftError] = useState<string | null>(null);
  const dirtyRef = useRef(false);
  const draftRef = useRef("");
  const baseRevisionRef = useRef("");
  const editorScope = useRef<{ conversation: string; root: string; path: string } | null>(null);
  const draftGeneration = useRef<HtmlDraftRequest | null>(null);

  useEffect(() => { dirtyRef.current = dirty; }, [dirty]);
  useEffect(() => { baseRevisionRef.current = baseRevision; }, [baseRevision]);
  useEffect(() => {
    const timer = window.setTimeout(() => setRenderedDraft(draft), eco ? 1000 : 220);
    return () => window.clearTimeout(timer);
  }, [draft, eco]);

  useLayoutEffect(() => {
    const scope = { conversation, root, path: pane.path };
    editorScope.current = scope;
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
    return () => {
      if (editorScope.current === scope) editorScope.current = null;
    };
  }, [conversation, root, pane.path]);

  useEffect(() => {
    const scope = editorScope.current;
    // The file is read again as soon as the pane is back in view.
    if (!scope || idle) return;
    let live = true;
    let running = false;
    let nextRefresh = 0;
    const isCurrent = () => live && editorScope.current === scope;
    const refresh = async () => {
      if (running || document.hidden) return;
      if (performance.now() < nextRefresh) return;
      running = true;
      try {
        const next = await api.projectWorkspacePreview(scope.conversation, scope.path, scope.root);
        if (!isCurrent()) return;
        nextRefresh = next.source_omitted ? performance.now() + 4000 : 0;
        if (next.path !== pane.path) onResolved(pane.path, next.path);
        onObserved(next.path, next.file_revision, Date.now());
        setPreview((current) => current?.revision === next.revision && current.path === next.path
          && current.url === next.url && current.workspace_root === next.workspace_root ? current : next);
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
        if (isCurrent()) setError(String(reason));
      } finally {
        running = false;
        if (isCurrent()) setLoading(false);
      }
    };
    void refresh();
    const timer = window.setInterval(refresh, eco ? 4000 : 1000);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      live = false;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [conversation, eco, idle, onObserved, onResolved, pane.path, root]);

  const save = async () => {
    const scope = editorScope.current;
    if (!scope || scope.path.startsWith("@linked/") || !preview || preview.path !== scope.path || !baseRevision || saving || !dirty || conflict) return;
    const submitted = draftRef.current;
    setSaving(true);
    setNotice(null);
    await completeScopedWorkspaceSave({
      save: () => api.projectWorkspaceSave(scope.conversation, scope.path, submitted, baseRevision, preview.workspace_root),
      isCurrent: () => editorScope.current === scope,
      apply: (result) => {
        if (result.status === "conflict") {
          setPreview(result.current);
          setConflict(result.current);
          setView("compare");
          setNotice(result.current.source_omitted
            ? "The newer file is too large to compare here. Your draft is still available to copy."
            : "A newer edit is on disk. Review both versions before choosing what to keep.");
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
      },
      fail: (reason) => setNotice(String(reason)),
      settle: () => setSaving(false),
    });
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
    if (!conflict || conflict.source_omitted) return;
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

  const linked = pane.path.startsWith("@linked/");
  const editable = !linked && ((preview?.kind === "html" && (!preview.source_omitted || dirty)) || preview?.kind === "markdown");
  const protocolPreviewUrl = IN_APP && preview?.url
    ? workspacePreviewUrl(convertFileSrc("", "consilium-workspace"), preview.url, preview.revision)
    : "";
  const showPreview = view === "preview" || view === "split";
  const htmlRoute = preview?.kind === "html" ? preview.url : null;
  const previewRoot = preview?.workspace_root;
  const previewPath = preview?.path;
  const previewContent = preview?.content;
  const sourceOmitted = preview?.source_omitted;
  const draftRequest = useMemo<HtmlDraftRequest | null>(() => {
    if (!IN_APP || linked || hidden || !showPreview || sourceOmitted || !htmlRoute || !previewRoot || previewPath !== pane.path || renderedDraft === previewContent) return null;
    return { conversation, path: pane.path, root: previewRoot, token: htmlRoute.split("/")[0], content: renderedDraft };
  }, [conversation, root, pane.path, linked, hidden, showPreview, sourceOmitted, htmlRoute, previewRoot, previewPath, previewContent, renderedDraft]);

  useLayoutEffect(() => {
    draftGeneration.current = draftRequest;
    return () => {
      if (draftGeneration.current === draftRequest) draftGeneration.current = null;
    };
  }, [draftRequest]);

  useEffect(() => {
    setHtmlDraft(null);
    setHtmlDraftError(null);
    const scope = editorScope.current;
    if (!draftRequest || !scope) return;
    return stageScopedWorkspaceDraft({
      stage: () => api.projectWorkspaceStageHtmlDraft(draftRequest.conversation, draftRequest.path, draftRequest.content, draftRequest.root, draftRequest.token),
      isCurrent: () => editorScope.current === scope && draftGeneration.current === draftRequest,
      publish: (nonce) => setHtmlDraft({ request: draftRequest, nonce }),
      fail: (reason) => setHtmlDraftError(String(reason)),
      release: (nonce) => api.projectWorkspaceReleaseHtmlDraft(draftRequest.token, nonce),
    });
  }, [draftRequest]);

  const htmlPreviewUrl = IN_APP && preview && htmlRoute && (!draftRequest || htmlDraft?.request === draftRequest)
    ? workspacePreviewUrl(convertFileSrc("", "consilium-workspace"), htmlRoute, preview.revision, htmlDraft?.request === draftRequest ? htmlDraft?.nonce : undefined)
    : null;
  const liveDocument = useMemo(() => preview ? previewDocument(preview, renderedDraft) : null, [preview, renderedDraft]);
  if (loading && !preview) return <div className="project-workspace-state">Loading preview…</div>;
  if (error && !preview) {
    const missing = linkedPaneMissingNotice(pane, error);
    if (missing) return <div className="project-workspace-state" role="status">{missing}</div>;
    return <div className="project-workspace-state project-workspace-error" role="alert">{error}</div>;
  }
  if (!preview) return null;
  if (editable) {
    const words = draft.trim() ? draft.trim().split(/\s+/).length : 0;
    const lines = draft ? draft.split(/\r?\n/).length : 1;
    const showSource = view === "source" || view === "split" || view === "compare";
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
            {!conflict.source_omitted && <button type="button" onClick={keepDraftAfterReview}>Keep my reviewed draft</button>}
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
              {conflict.source_omitted
                ? <p>Open the newer file to preview it. Its source exceeds the 2 MiB editor limit.</p>
                : <pre><code>{conflict.content}</code></pre>}
            </section>
          )}
          {showPreview && !hidden && preview.kind === "html" && IN_APP && (htmlPreviewUrl ? (
            <BridgedFrame
              key={`${preview.path}:${preview.kind}`}
              windowKey={`${conversation}:${pane.path}`}
              name="consilium-project-workspace-preview"
              title={`Live HTML preview: ${preview.name}`}
              src={htmlPreviewUrl}
            />
          ) : (
            <div className="project-workspace-state" role="status">{htmlDraftError || "Updating HTML preview…"}</div>
          ))}
          {showPreview && !hidden && preview.kind === "html" && !IN_APP && (
            <BridgedFrame
              key={`${preview.path}:${preview.kind}`}
              windowKey={`${conversation}:${pane.path}`}
              title={`Demo window: ${preview.name}`}
              srcDoc={renderedDraft}
            />
          )}
          {showPreview && liveDocument && (
            <iframe
              key={`${preview.path}:${preview.kind}`}
              title={`Unsaved ${preview.kind} preview: ${preview.name}`}
              sandbox=""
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
      {!linked && preview.source_omitted && (
        <small className="project-workspace-address-note">Preview only. HTML source editing supports files up to 2 MiB.</small>
      )}
      {preview.kind === "html" && protocolPreviewUrl && !hidden && (
        <BridgedFrame
          key={preview.revision}
          windowKey={`${conversation}:${pane.path}`}
          name="consilium-project-workspace-preview"
          title={`Live project preview: ${preview.name}`}
          src={protocolPreviewUrl}
        />
      )}
      {linked && liveDocument && (
        <iframe key={preview.revision} title={`Linked ${preview.kind} preview: ${preview.name}`}
          sandbox="" referrerPolicy="no-referrer" srcDoc={liveDocument} />
      )}
      {(preview.kind === "image" || preview.kind === "svg") && (
        <div className="project-workspace-image"><img src={preview.content} alt={preview.name} /></div>
      )}
      {preview.kind === "mermaid" && (
        <Suspense fallback={<div className="project-workspace-state">Loading diagram…</div>}>
          <WorkspaceMermaid source={preview.content} eco={eco} />
        </Suspense>
      )}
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
  idle,
  update,
}: {
  conversation: string;
  root: string | null;
  pane: WorkspacePane;
  layout: WorkspaceLayout;
  agents: readonly AgentInfo[];
  eco: boolean;
  hidden: boolean;
  idle: boolean;
  update: (change: LayoutUpdate) => void;
}) {
  const selected = layout.selected === pane.path;
  const maximized = layout.maximized === pane.path;
  const target = workspaceTarget(pane.path);
  const label = pane.title || workspacePaneLabel(pane.path);
  const [transferring, setTransferring] = useState(false);
  const [shareNotice, setShareNotice] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const [openedHere, setOpenedHere] = useState<string | null>(null);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const resolve = useCallback((requested: string, resolved: string) => {
    update((current) => resolveWorkspacePane(current, requested, resolved));
  }, [update]);
  const observe = useCallback((path: string, revision: string, observedAt: number) => {
    update((current) => observeWorkspaceRevision(current, path, revision, observedAt));
  }, [update]);
  const saved = useCallback((path: string, revision: string, changedAt: number) => {
    update((current) => recordWorkspaceRevision(current, path, revision, "human", changedAt));
  }, [update]);
  const exportCopy = async (from: string) => {
    const name = pane.path.split(/[\\/]/).pop() || label;
    const extension = /\.([^.]+)$/.exec(name)?.[1];
    setExporting(true);
    setShareNotice(null);
    try {
      const destination = await saveDialog({
        title: `Export ${name}`,
        defaultPath: name,
        filters: extension ? [{ name: `${extension.toUpperCase()} file`, extensions: [extension] }] : undefined,
      });
      if (!destination) return;
      await api.projectWorkspaceExport(conversation, pane.path, from, destination);
      setShareNotice(`Exported ${destination.split(/[\\/]/).pop()}`);
    } catch (reason) {
      setShareNotice(String(reason));
    } finally {
      setExporting(false);
    }
  };
  const copyLinked = async (from: string) => {
    setTransferring(true);
    setShareNotice(null);
    try {
      const path = await api.projectWorkspaceCopyLinked(conversation, pane.path, from);
      if (!mounted.current) return;
      setOpenedHere(path);
      update((current) => openWorkspacePane(current, path, "human"));
    } catch (reason) {
      if (mounted.current) setShareNotice(String(reason));
    } finally {
      if (mounted.current) setTransferring(false);
    }
  };
  return (
    <article
      hidden={hidden}
      className={`project-workspace-pane${selected ? " selected" : ""}${maximized ? " maximized" : ""}`}
      onPointerDown={() => update((current) => ({ ...current, selected: pane.path }))}
    >
      <header>
        <div className="project-workspace-pane-title" title={pane.path}>
          <b>{label}</b>
          {target.kind === "file" && <small>{pane.path}</small>}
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
          {IN_APP && root && target.kind === "file" && (
            <button type="button" className="link" disabled={exporting}
              title="Save a copy of this file somewhere else. Unsaved edits are not included."
              aria-label={`Export a copy of ${pane.path}`}
              onClick={(event) => {
                event.stopPropagation();
                void exportCopy(root);
              }}>{exporting ? "Exporting…" : "Export"}</button>
          )}
          {IN_APP && root && pane.path.startsWith("@linked/") && (
            <button type="button" className="link" disabled={transferring}
              title="Open a verified working copy in a new folder within this project"
              onClick={(event) => {
                event.stopPropagation();
                if (openedHere) update((current) => openWorkspacePane(current, openedHere, "human"));
                else void copyLinked(root);
              }}>{transferring ? "Copying…" : openedHere ? "Open project copy" : "Copy to project"}</button>
          )}
          {root && target.kind === "file" && !pane.path.startsWith("@linked/") && (
            <button type="button" className="link" disabled={transferring}
              title="Share this bounded file bundle with linked computers"
              aria-label={`Share ${pane.path} with linked computers`}
              onClick={(event) => {
                event.stopPropagation();
                setTransferring(true);
                setShareNotice(null);
                void api.projectWorkspaceShare(conversation, pane.path, root).then((count) => {
                  setShareNotice(count > 0
                    ? `Queued for ${count} linked computer${count === 1 ? "" : "s"}`
                    : "No connected computer shares this conversation");
                }).catch((reason) => setShareNotice(String(reason))).finally(() => setTransferring(false));
              }}>{transferring ? "Sharing…" : "Share"}</button>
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
      {target.kind !== "file" ? (
        <WorkspaceAddressPane conversation={conversation} target={target} title={label} hidden={idle} />
      ) : root ? (
        <WorkspacePreview
          conversation={conversation}
          root={root}
          pane={pane}
          eco={eco}
          hidden={hidden}
          idle={idle}
          onResolved={resolve}
          onObserved={observe}
          onSaved={saved}
        />
      ) : (
        <p className="project-workspace-needs-folder">This file needs the conversation's project folder. Choose one for this conversation to show it.</p>
      )}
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
  root: string | null;
  layout: WorkspaceLayout;
  agents: readonly AgentInfo[];
  eco: boolean;
  hidden: boolean;
  update: (change: LayoutUpdate) => void;
  openFile: () => void;
}) {
  const [previewScheme, setPreviewScheme] = useState<PreviewScheme>(() => {
    try { return readPreviewScheme(localStorage.getItem(PREVIEW_SCHEME_KEY)); } catch { return "native"; }
  });
  const visible = visibleWorkspacePanes(layout);
  const visiblePaths = new Set(visible.map((pane) => pane.path));
  const overflow = workspaceOverflowPanes(layout);
  const [entry, setEntry] = useState("");
  const [entryError, setEntryError] = useState(false);
  const openEntry = () => {
    const address = workspaceAddressFromEntry(entry);
    setEntryError(!address);
    if (!address) return;
    update((current) => openWorkspacePane(current, address, "human"));
    setEntry("");
  };
  // What is shown in the workspace keeps its own colours; this only tells a page that has both
  // a light and a dark palette which one to use (preview-scheme.mjs).
  const previewStyle = { "--workspace-preview-scheme": previewColorScheme(previewScheme, getComputedStyle(document.documentElement).colorScheme) } as CSSProperties;
  return (
    <section className="project-workspace" aria-label="Project Workspace" hidden={hidden}>
      <header className="project-workspace-head">
        <div>
          <strong>Project Workspace</strong>
          {root && <small title={root}>{root.split(/[\\/]/).filter(Boolean).pop()}</small>}
        </div>
        <form className="project-workspace-address-entry" onSubmit={(event) => { event.preventDefault(); openEntry(); }}>
          <input
            type="text"
            value={entry}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            aria-label="Web address or map point to open"
            aria-invalid={entryError}
            placeholder="Web address, or map 48.85, 2.35"
            onChange={(event) => { setEntry(event.target.value); setEntryError(false); }}
          />
          <button type="submit" className="btn small-btn" disabled={!entry.trim()}>Open</button>
          {entryError && <small role="alert">Enter a secure web address (https) or map latitude, longitude.</small>}
        </form>
        {root && <span className="project-workspace-live"><i /> {eco ? "Eco live" : "Live"}</span>}
        <button type="button" className="btn small-btn project-workspace-scheme"
          data-chat-hint="Which palette a page with both a light and a dark one uses here: Native (this computer's setting), Match app theme, Light or Dark. Pages keep their own colours either way."
          aria-label={`Preview colours: ${PREVIEW_SCHEME_LABELS[previewScheme]}. Press to change.`}
          onClick={() => setPreviewScheme((current) => {
            const next = nextPreviewScheme(current);
            try { localStorage.setItem(PREVIEW_SCHEME_KEY, next); } catch { /* the choice lasts until the app closes */ }
            return next;
          })}>
          Preview: {PREVIEW_SCHEME_LABELS[previewScheme]}
        </button>
        {root && layout.panes.length > 0 && <button type="button" className="btn small-btn" onClick={openFile}>Open file</button>}
        <button type="button" className="btn small-btn" title="Close the workspace; what is open in it stays ready"
          onClick={() => update(toggleWorkspace)}>
          Close
        </button>
      </header>
      {overflow.length > 0 && (
        <div className="project-workspace-tabs" role="tablist" aria-label="Additional workspace panes">
          {overflow.map((pane) => (
            <button key={pane.path} type="button" role="tab" aria-selected={visible.some((item) => item.path === pane.path)}
              onClick={() => update((current) => ({ ...current, selected: pane.path, maximized: null }))}>
              {pane.title || workspacePaneLabel(pane.path)}
            </button>
          ))}
        </div>
      )}
      {layout.panes.length === 0 && (
        <div className="project-workspace-empty-box">
          <b>Nothing open yet</b>
          <p>Type a web address or a map point above{root ? ", or open a project file" : ""}. AIs in this conversation can open things here too.</p>
          {root && <button type="button" className="btn small-btn" onClick={openFile}>Open a project file</button>}
        </div>
      )}
      <div className={`project-workspace-grid tiles-${visible.length}`} style={previewStyle}>
        {layout.panes.map((pane) => (
          <PaneCard key={`${conversation}\u0000${root}\u0000${pane.path}`} conversation={conversation} root={root} pane={pane} layout={layout} agents={agents} eco={eco} hidden={!visiblePaths.has(pane.path)} idle={hidden || !visiblePaths.has(pane.path)} update={update} />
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
