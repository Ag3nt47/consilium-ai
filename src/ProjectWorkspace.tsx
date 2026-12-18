import { useCallback, useEffect, useLayoutEffect, useMemo, useState, type CSSProperties } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api, IN_APP, type AgentInfo, type ChatEvent, type ProjectWorkspacePreview } from "./api";
import { materialPreviewDocument, type MaterialDocument } from "./materials.mjs";
import { participantColor } from "./chat-highlights.mjs";
import { openScopedWorkspaceFile, workspacePreviewUrl } from "./project-workspace-actions.mjs";
import {
  applyWorkspaceEvents,
  closeWorkspacePane,
  emptyWorkspaceLayout,
  loadWorkspaceLayout,
  moveWorkspacePane,
  openWorkspacePane,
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

  const layout = loadedFor === conversation ? stored : emptyWorkspaceLayout();
  const update = useCallback((change: LayoutUpdate) => {
    setStored((current) => typeof change === "function" ? change(current) : change);
  }, []);
  return { layout, update };
}

function previewDocument(preview: ProjectWorkspacePreview): string | null {
  if (preview.kind !== "markdown") return null;
  const material: MaterialDocument = {
    version: 1,
    title: preview.name,
    format: "markdown",
    content: preview.content,
    height: 640,
    filename: preview.name,
  };
  return materialPreviewDocument(material);
}

function ownerName(id: string, agents: readonly AgentInfo[]) {
  if (id === "human") return "You";
  return agents.find((agent) => agent.id === id)?.name ?? id;
}

function WorkspacePreview({
  conversation,
  root,
  pane,
  eco,
  onResolved,
}: {
  conversation: string;
  root: string;
  pane: WorkspacePane;
  eco: boolean;
  onResolved: (requested: string, resolved: string) => void;
}) {
  const [preview, setPreview] = useState<ProjectWorkspacePreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useLayoutEffect(() => {
    setPreview(null);
    setError(null);
    setLoading(true);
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
        setPreview((current) => current?.revision === next.revision && current.path === next.path ? current : next);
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
  }, [conversation, eco, onResolved, pane.path, root]);

  const markdown = useMemo(() => preview ? previewDocument(preview) : null, [preview]);
  if (loading && !preview) return <div className="project-workspace-state">Loading preview…</div>;
  if (error && !preview) {
    return <div className="project-workspace-state project-workspace-error" role="alert">{error}</div>;
  }
  if (!preview) return null;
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
          src={workspacePreviewUrl(
            IN_APP ? convertFileSrc("", "consilium-workspace") : "consilium-workspace://localhost",
            preview.url,
            preview.revision,
          )}
        />
      )}
      {preview.kind === "markdown" && markdown && (
        <iframe
          key={preview.revision}
          title={`Markdown preview: ${preview.name}`}
          sandbox=""
          referrerPolicy="no-referrer"
          srcDoc={markdown}
        />
      )}
      {(preview.kind === "image" || preview.kind === "svg") && (
        <div className="project-workspace-image"><img src={preview.content} alt={preview.name} /></div>
      )}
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
  update,
}: {
  conversation: string;
  root: string;
  pane: WorkspacePane;
  layout: WorkspaceLayout;
  agents: readonly AgentInfo[];
  eco: boolean;
  update: (change: LayoutUpdate) => void;
}) {
  const selected = layout.selected === pane.path;
  const maximized = layout.maximized === pane.path;
  const resolve = useCallback((requested: string, resolved: string) => {
    update((current) => resolveWorkspacePane(current, requested, resolved));
  }, [update]);
  return (
    <article
      className={`project-workspace-pane${selected ? " selected" : ""}${maximized ? " maximized" : ""}`}
      onPointerDown={() => update((current) => ({ ...current, selected: pane.path }))}
    >
      <header>
        <div className="project-workspace-pane-title" title={pane.path}>
          <b>{pane.title || pane.path.split("/").pop()}</b>
          <small>{pane.path}</small>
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
      <WorkspacePreview conversation={conversation} root={root} pane={pane} eco={eco} onResolved={resolve} />
    </article>
  );
}

export function ProjectWorkspacePanel({
  conversation,
  root,
  layout,
  agents,
  eco,
  update,
  openFile,
}: {
  conversation: string;
  root: string;
  layout: WorkspaceLayout;
  agents: readonly AgentInfo[];
  eco: boolean;
  update: (change: LayoutUpdate) => void;
  openFile: () => void;
}) {
  const visible = visibleWorkspacePanes(layout);
  const overflow = workspaceOverflowPanes(layout);
  return (
    <section className="project-workspace" aria-label="Project Workspace">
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
        {visible.map((pane) => (
          <PaneCard key={`${root}\u0000${pane.path}`} conversation={conversation} root={root} pane={pane} layout={layout} agents={agents} eco={eco} update={update} />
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
      const result = await openScopedWorkspaceFile({
        conversation,
        root,
        pick: api.pickWorkspaceFile,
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
