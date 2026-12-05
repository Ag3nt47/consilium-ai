import { useEffect, useMemo, useRef, useState } from "react";
import { api, type Attachment, type InstalledModule, type ModuleAction, type ModuleCatalog } from "./api";
import { moduleFileName, moduleLaunchPrompt, validateModuleFiles } from "./module-launch.mjs";

type Launch = (prompt: string, attachments: Attachment[]) => Promise<void>;

function actionKey(module: InstalledModule, action: ModuleAction): string {
  return `${module.id}/${action.id}`;
}

function connectorLabel(state: string): string {
  if (state === "running") return "Running";
  if (state === "installed") return "Detected";
  return "Not detected";
}

export default function ModulesPanel({ conversation, launch, close }: {
  conversation: string | null;
  launch: Launch;
  close: () => void;
}) {
  const [catalog, setCatalog] = useState<ModuleCatalog | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  const [running, setRunning] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    let live = true;
    api.modulesCatalog()
      .then((result) => { if (live) setCatalog(result); })
      .catch((error) => { if (live) setLoadError(String(error)); });
    heading.current?.focus({ preventScroll: true });
    return () => { live = false; };
  }, []);

  const actionCount = useMemo(
    () => catalog?.modules.reduce((count, module) => count + module.actions.length, 0) ?? 0,
    [catalog],
  );

  async function choose(module: InstalledModule, action: ModuleAction) {
    setActionError(null);
    try {
      const paths = await api.pickFiles();
      if (!paths.length) return;
      const issue = validateModuleFiles(paths, action.files);
      if (issue) return setActionError(`${action.name}: ${issue}`);
      setPicked((current) => ({ ...current, [actionKey(module, action)]: paths }));
    } catch (error) {
      setActionError(`Couldn't choose files: ${error}`);
    }
  }

  async function run(module: InstalledModule, action: ModuleAction) {
    const key = actionKey(module, action);
    const paths = picked[key] ?? [];
    const issue = validateModuleFiles(paths, action.files);
    if (issue) return setActionError(`${action.name}: ${issue}`);
    if (!conversation) return setActionError("Open a conversation before running a module.");
    setActionError(null);
    setRunning(key);
    try {
      const attachments = paths.length ? await api.attachFiles(conversation, paths) : [];
      await launch(moduleLaunchPrompt(module, action), attachments);
      close();
    } catch (error) {
      setActionError(`Couldn't run ${action.name}: ${error}`);
      setRunning(null);
    }
  }

  return (
    <div className="modal-backdrop" onClick={() => !running && close()}>
      <div
        className="modal modules-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="modules-title"
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => { if (event.key === "Escape" && !running) close(); }}
      >
        <div className="modules-heading">
          <div>
            <h2 id="modules-title" tabIndex={-1} ref={heading}>Modules</h2>
            <p className="muted small">Optional local workflows that run through the same council, permissions, and approvals as an ordinary message.</p>
          </div>
          <span className="module-count" aria-label={`${actionCount} module actions`}>{actionCount}</span>
        </div>

        {!catalog && !loadError && <p className="muted" role="status">Reading installed modules…</p>}
        {loadError && <p className="error" role="alert">Couldn't read installed modules: {loadError}</p>}
        {catalog && catalog.modules.length === 0 && (
          <div className="module-empty">
            <b>No modules installed yet</b>
            <p className="muted small">Put each module in its own folder here, with a <code>module.json</code> manifest:</p>
            <code className="module-directory">{catalog.directory}</code>
          </div>
        )}

        {catalog?.modules.map((module) => (
          <section className="module-card" key={module.id} aria-labelledby={`module-${module.id}`}>
            <header>
              <div>
                <h3 id={`module-${module.id}`}>{module.name}</h3>
                <span className="module-id">{module.id} · v{module.version}</span>
              </div>
              <span aria-hidden="true" className="module-mark">◇</span>
            </header>
            <p>{module.description}</p>
            {module.connector && (
              <div className={`module-connector ${module.connector.state}`} role="status">
                <div className="module-connector-heading">
                  <b>{connectorLabel(module.connector.state)}</b>
                  {module.connector.version && <span>v{module.connector.version}</span>}
                </div>
                {module.connector.executable && (
                  <code title={module.connector.executable}>{module.connector.executable}</code>
                )}
                <span className="muted small">{module.connector.note}</span>
                <span className="module-update-scope">
                  Supported update scope: {module.connector.supported_updates.join(" · ")}
                </span>
              </div>
            )}
            <div className="module-actions">
              {module.actions.map((action) => {
                const key = actionKey(module, action);
                const paths = picked[key] ?? [];
                const busy = running === key;
                return (
                  <article className="module-action" key={action.id}>
                    <div className="module-action-copy">
                      <b>{action.name}</b>
                      {action.description && <span className="muted small">{action.description}</span>}
                      {action.files && (
                        <span className="module-file-rule">
                          {action.files.required ? "Files required" : "Files optional"}
                          {action.files.extensions.length ? ` · ${action.files.extensions.map((value) => `.${value}`).join(", ")}` : " · any type"}
                        </span>
                      )}
                    </div>
                    {action.files && (
                      <div className="module-files">
                        <button type="button" className="btn ghost small-btn" disabled={Boolean(running)} onClick={() => void choose(module, action)}>
                          {paths.length ? "Change files" : action.files.multiple ? "Choose files" : "Choose file"}
                        </button>
                        {paths.length > 0 && (
                          <span className="muted small" title={paths.join("\n")}>{paths.map(moduleFileName).join(", ")}</span>
                        )}
                      </div>
                    )}
                    <div className="row module-run-row">
                      <details>
                        <summary>Workflow prompt</summary>
                        <pre>{action.prompt}</pre>
                      </details>
                      <button type="button" className="btn primary" disabled={Boolean(running) || !conversation} onClick={() => void run(module, action)}>
                        {busy ? "Starting…" : "Run"}
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          </section>
        ))}

        {catalog && catalog.issues.length > 0 && (
          <details className="module-issues">
            <summary>{catalog.issues.length} module {catalog.issues.length === 1 ? "issue" : "issues"}</summary>
            <ul>{catalog.issues.map((issue) => <li key={issue}>{issue}</li>)}</ul>
          </details>
        )}
        {actionError && <p className="error small" role="alert">{actionError}</p>}
        <div className="row end">
          <button type="button" className="btn ghost" disabled={Boolean(running)} onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}
