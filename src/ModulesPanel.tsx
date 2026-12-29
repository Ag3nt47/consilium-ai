import { useEffect, useMemo, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  api,
  IN_APP,
  type Attachment,
  type InstalledModule,
  type ModuleAction,
  type ModuleCatalog,
  type ModuleConnectorStatus,
  type ModulePackageInspection,
  type TrustedPublisher,
} from "./api";
import { builtinModuleReleaseUrl, moduleActionAllowed, moduleFileName, moduleLaunchPrompt, refreshedAngeronaAction, validateModuleFiles } from "./module-launch.mjs";

type Launch = (prompt: string, attachments: Attachment[]) => Promise<void>;

async function ownedRepositories(): Promise<string[]> {
  if (!IN_APP) return [];
  try {
    return (await api.githubAccountProjects(null)).map(project => project.github);
  } catch {
    return [];
  }
}

function actionKey(module: InstalledModule, action: ModuleAction): string {
  return `${module.id}/${action.id}`;
}

function connectorLabel(state: ModuleConnectorStatus["state"]): string {
  if (state === "running") return "Running";
  if (state === "installed") return "Detected";
  if (state === "portable_ready") return "Portable ready";
  return "Not detected";
}

function installLabel(inspection: ModulePackageInspection): string {
  if (inspection.install_action === "update") {
    return `Update ${inspection.existing_version ?? ""} → v${inspection.module_version}`.trim();
  }
  if (inspection.install_action === "reinstall") return `Reinstall v${inspection.module_version}`;
  if (inspection.install_action === "replace_local") return `Replace local folder with v${inspection.module_version}`;
  return `Install v${inspection.module_version}`;
}

export default function ModulesPanel({ conversation, launch, openHarnesses, close }: {
  conversation: string | null;
  launch: Launch;
  openHarnesses: () => void;
  close: () => void;
}) {
  const [catalog, setCatalog] = useState<ModuleCatalog | null>(null);
  const [repositories, setRepositories] = useState<string[]>([]);
  const releaseRequest = useRef(0);
  const [publishers, setPublishers] = useState<TrustedPublisher[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  const [running, setRunning] = useState<string | null>(null);
  const [busyPackage, setBusyPackage] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [packageNotice, setPackageNotice] = useState<string | null>(null);
  const [inspection, setInspection] = useState<ModulePackageInspection | null>(null);
  const [confirmRemoveId, setConfirmRemoveId] = useState<string | null>(null);
  const [showPublishers, setShowPublishers] = useState(false);
  const [publisherId, setPublisherId] = useState("");
  const [keyId, setKeyId] = useState("");
  const [publicKey, setPublicKey] = useState("");
  const [publisherNote, setPublisherNote] = useState("");
  const heading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    let live = true;
    Promise.all([
      api.modulesCatalog(),
      api.modulePublishers().catch(() => [] as TrustedPublisher[]),
    ])
      .then(([loadedCatalog, loadedPublishers]) => {
        if (!live) return;
        setCatalog(loadedCatalog);
        setPublishers(loadedPublishers);
        if (loadedCatalog.modules.some(module => module.builtin)) {
          void ownedRepositories().then(owned => { if (live) setRepositories(owned); });
        }
      })
      .catch((error) => { if (live) setLoadError(String(error)); });
    heading.current?.focus({ preventScroll: true });
    return () => { live = false; releaseRequest.current++; };
  }, []);

  async function openReleases(module: InstalledModule, url: string) {
    const request = ++releaseRequest.current;
    setActionError(null);
    const owned = await ownedRepositories();
    if (request !== releaseRequest.current) return;
    setRepositories(owned);
    if (!module.builtin || builtinModuleReleaseUrl(module.id, owned) !== url) {
      setActionError("Could not verify this repository in your current GitHub account.");
      return;
    }
    try {
      await openUrl(url);
    } catch (error) {
      if (request === releaseRequest.current) setActionError(`Couldn't open ${module.name} releases: ${error}`);
    }
  }

  function releaseLink(module: InstalledModule) {
    const url = module.builtin ? builtinModuleReleaseUrl(module.id, repositories) : null;
    return url && (
      <div className="module-card-controls">
        <button type="button" className="btn ghost small-btn" title={url} onClick={() => void openReleases(module, url)}>
          View releases in your repository
        </button>
      </div>
    );
  }

  const actionCount = useMemo(
    () => catalog?.modules.reduce((count, module) => count + module.actions.length, 0) ?? 0,
    [catalog],
  );
  const rendererCount = useMemo(
    () => catalog?.modules.reduce((count, module) => count + module.renderers.length, 0) ?? 0,
    [catalog],
  );

  const busy = Boolean(running) || busyPackage;

  async function pickAndInspect(expectedModuleId?: string) {
    setActionError(null);
    setPackageNotice(null);
    setConfirmRemoveId(null);
    try {
      const path = await api.pickModulePackage();
      if (!path) return;
      setBusyPackage(true);
      const result = await api.inspectModulePackage(path);
      if (expectedModuleId && result.module_id !== expectedModuleId) {
        setActionError(`Selected package is for "${result.module_id}", not "${expectedModuleId}".`);
        return;
      }
      setInspection(result);
    } catch (error) {
      setActionError(`Couldn't inspect package: ${error}`);
    } finally {
      setBusyPackage(false);
    }
  }

  async function installInspected() {
    if (!inspection || !inspection.can_install || !inspection.key_fingerprint) return;
    setActionError(null);
    setPackageNotice(null);
    setBusyPackage(true);
    try {
      const allowReplace = inspection.install_action !== "install";
      const updated = await api.installModulePackage(inspection.package_path, allowReplace, {
        module_id: inspection.module_id,
        module_version: inspection.module_version,
        publisher_id: inspection.publisher_id,
        key_id: inspection.key_id,
        key_fingerprint: inspection.key_fingerprint,
        manifest_sha256: inspection.manifest_sha256,
        install_action: inspection.install_action,
        existing_version: inspection.existing_version,
        existing_publisher_id: inspection.existing_publisher_id,
        existing_manifest_sha256: inspection.existing_manifest_sha256,
      });
      setCatalog(updated);
      setPackageNotice(`Installed ${inspection.module_name} v${inspection.module_version} (${inspection.publisher_id}).`);
      setInspection(null);
    } catch (error) {
      setActionError(`Couldn't install module package: ${error}`);
    } finally {
      setBusyPackage(false);
    }
  }

  async function removeInstalled(module: InstalledModule) {
    setActionError(null);
    setPackageNotice(null);
    setBusyPackage(true);
    try {
      const updated = await api.removeModule(module.id);
      setCatalog(updated);
      setConfirmRemoveId(null);
      setInspection((current) => (current?.module_id === module.id ? null : current));
      setPackageNotice(`Removed ${module.name} (${module.id}).`);
    } catch (error) {
      setActionError(`Couldn't remove ${module.name}: ${error}`);
    } finally {
      setBusyPackage(false);
    }
  }

  async function addPublisher(event: React.FormEvent) {
    event.preventDefault();
    setActionError(null);
    setPackageNotice(null);
    setBusyPackage(true);
    try {
      const next = await api.addModulePublisher(publisherId, keyId, publicKey, publisherNote);
      setPublishers(next);
      setPublisherId("");
      setKeyId("");
      setPublicKey("");
      setPublisherNote("");
      if (inspection) {
        setInspection(await api.inspectModulePackage(inspection.package_path));
      }
    } catch (error) {
      setActionError(`Couldn't add trusted publisher: ${error}`);
    } finally {
      setBusyPackage(false);
    }
  }

  async function removePublisher(entry: TrustedPublisher) {
    setActionError(null);
    setBusyPackage(true);
    try {
      const next = await api.removeModulePublisher(entry.publisher_id, entry.key_id);
      setPublishers(next);
      if (inspection) {
        setInspection(await api.inspectModulePackage(inspection.package_path));
      }
    } catch (error) {
      setActionError(`Couldn't remove trusted publisher: ${error}`);
    } finally {
      setBusyPackage(false);
    }
  }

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
    if (!moduleActionAllowed(module, action)) return setActionError("The detected Angerona source checkout supports status inspection only.");
    const key = actionKey(module, action);
    const paths = picked[key] ?? [];
    const issue = validateModuleFiles(paths, action.files);
    if (issue) return setActionError(`${action.name}: ${issue}`);
    if (!conversation) return setActionError("Open a conversation before running a module.");
    setActionError(null);
    setRunning(key);
    try {
      if (module.connector?.adapter === "angerona") {
        const freshCatalog = await api.modulesCatalog();
        setCatalog(freshCatalog);
        ({ module, action } = refreshedAngeronaAction(freshCatalog, module, action));
        const freshIssue = validateModuleFiles(paths, action.files);
        if (freshIssue) throw new Error(freshIssue);
      }
      const attachments = paths.length ? await api.attachFiles(conversation, paths) : [];
      await launch(moduleLaunchPrompt(module, action), attachments);
      close();
    } catch (error) {
      setActionError(`Couldn't run ${action.name}: ${error}`);
      setRunning(null);
    }
  }

  return (
    <div className="modal-backdrop" onClick={() => !busy && close()}>
      <div
        className="modal modules-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="modules-title"
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => { if (event.key === "Escape" && !busy) close(); }}
      >
        <div className="modules-heading">
          <div>
            <h2 id="modules-title" tabIndex={-1} ref={heading}>Modules</h2>
            <p className="muted small">Optional workflows plus network-blocked Project Workspace renderers. Workflows use ordinary council permissions; renderers receive only selected file bytes in a sandbox.</p>
          </div>
          <span className="module-count" aria-label={`${actionCount} module actions and ${rendererCount} renderers`}>{actionCount} · {rendererCount} view</span>
        </div>

        <div className="module-toolbar">
          <button type="button" className="btn ghost small-btn" disabled={busy} onClick={openHarnesses}
            aria-haspopup="dialog" title="Choose a cloud or local AI to run a harness">
            Harness pilots
          </button>
          <button type="button" className="btn ghost small-btn" disabled={busy} onClick={() => void pickAndInspect()}>
            Install package…
          </button>
          <button
            type="button"
            className="btn ghost small-btn"
            disabled={busy}
            aria-expanded={showPublishers}
            onClick={() => setShowPublishers((open) => !open)}
          >
            Trusted publishers ({publishers.length})
          </button>
        </div>

        {showPublishers && (
          <section className="module-publishers" aria-label="Trusted module publishers">
            <div className="module-publishers-header">
              <b>Trusted publishers</b>
              <span className="muted small">Signed module packages verify Ed25519 signatures against these keys.</span>
            </div>
            {publishers.length === 0 ? (
              <p className="muted small">No publisher keys added yet.</p>
            ) : (
              <ul className="module-publisher-list">
                {publishers.map((entry) => (
                  <li key={`${entry.publisher_id}:${entry.key_id}`}>
                    <div>
                      <code>{entry.publisher_id} · {entry.key_id}</code>
                      <span className="muted small" title={entry.fingerprint}>{entry.fingerprint.slice(0, 23)}…</span>
                      {entry.note && <span className="muted small">{entry.note}</span>}
                    </div>
                    <button
                      type="button"
                      className="btn ghost small-btn"
                      disabled={busy}
                      onClick={() => void removePublisher(entry)}
                    >
                      Remove key
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <form className="module-publisher-form" onSubmit={(event) => void addPublisher(event)}>
              <input
                type="text"
                placeholder="Publisher ID"
                value={publisherId}
                onChange={(event) => setPublisherId(event.target.value)}
                required
              />
              <input
                type="text"
                placeholder="Key ID (e.g. main-2026)"
                value={keyId}
                onChange={(event) => setKeyId(event.target.value)}
                required
              />
              <input
                type="text"
                placeholder="Ed25519 public key (base64 or 64 hex)"
                value={publicKey}
                onChange={(event) => setPublicKey(event.target.value)}
                required
              />
              <input
                type="text"
                placeholder="Note (optional)"
                value={publisherNote}
                onChange={(event) => setPublisherNote(event.target.value)}
              />
              <button type="submit" className="btn primary small-btn" disabled={busy}>Add key</button>
            </form>
          </section>
        )}

        {inspection && (
          <section
            className={`module-package-preview ${inspection.can_install ? "verified" : "blocked"}`}
            aria-label="Signed module package preview"
          >
            <header>
              <div>
                <h3>{inspection.module_name}</h3>
                <span className="module-id">{inspection.module_id} · v{inspection.module_version}</span>
              </div>
              <span className={`module-badge ${inspection.signature_valid && inspection.trusted ? "signed" : "untrusted"}`}>
                {inspection.signature_valid && inspection.trusted ? "Verified signature" : "Not verified"}
              </span>
            </header>
            <p>{inspection.description}</p>
            <div className="module-package-meta">
              <span>Publisher: <code>{inspection.publisher_id}</code> (key <code>{inspection.key_id}</code>)</span>
              <span>Manifest SHA-256: <code title={inspection.manifest_sha256}>{inspection.manifest_sha256.slice(0, 16)}…</code></span>
              {inspection.key_fingerprint && (
                <span>Key fingerprint: <code title={inspection.key_fingerprint}>{inspection.key_fingerprint.slice(0, 23)}…</code></span>
              )}
              <span>Actions ({inspection.actions.length}): {inspection.actions.join(", ")}</span>
              <span>Workspace renderers ({inspection.renderers.length}): {inspection.renderers.join(", ") || "none"}</span>
              {inspection.connector_adapter && <span>Connector: <code>{inspection.connector_adapter}</code></span>}
            </div>
            {inspection.block_reason && (
              <p className="error small" role="alert">
                {inspection.block_reason}
                {!inspection.trusted && " Open Trusted publishers above to add this publisher's public key first."}
              </p>
            )}
            <div className="row end">
              <button type="button" className="btn ghost small-btn" disabled={busy} onClick={() => setInspection(null)}>
                Cancel
              </button>
              <button
                type="button"
                className="btn primary small-btn"
                disabled={busy || !inspection.can_install}
                onClick={() => void installInspected()}
              >
                {busyPackage ? "Installing…" : installLabel(inspection)}
              </button>
            </div>
          </section>
        )}

        {packageNotice && <p className="muted small" role="status">{packageNotice}</p>}
        {!catalog && !loadError && <p className="muted" role="status">Reading installed modules…</p>}
        {loadError && <p className="error" role="alert">Couldn't read installed modules: {loadError}</p>}
        {catalog && catalog.modules.length === 0 && (
          <div className="module-empty">
            <b>No modules installed yet</b>
            <p className="muted small">Install a signed <code>.consilium-module.json</code> package above, or put a folder with a <code>module.json</code> manifest here:</p>
            <code className="module-directory">{catalog.directory}</code>
          </div>
        )}

        {catalog?.modules.map((module) => (
          <section className="module-card" key={module.id} aria-labelledby={`module-${module.id}`}>
            <header>
              <div>
                <h3 id={`module-${module.id}`}>{module.name}</h3>
                <span className="module-id">{module.id} · v{module.version}</span>
                {module.builtin ? (
                  <span className="module-badge">Built in</span>
                ) : (
                  <span
                    className={`module-badge ${module.package ? "signed" : "local"}`}
                    title={module.package ? `Key ${module.package.key_id} · ${module.package.manifest_sha256}` : "Manually placed local module.json"}
                  >
                    {module.package ? `Signed · ${module.package.publisher_id}` : "Local folder"}
                  </span>
                )}
              </div>
              {releaseLink(module)}
              {!module.builtin && (
                <div className="module-card-controls">
                  <button
                    type="button"
                    className="btn ghost small-btn"
                    disabled={busy}
                    onClick={() => void pickAndInspect(module.id)}
                  >
                    Update…
                  </button>
                  {confirmRemoveId === module.id ? (
                    <>
                      <button
                        type="button"
                        className="btn danger small-btn"
                        disabled={busy}
                        onClick={() => void removeInstalled(module)}
                      >
                        Confirm remove
                      </button>
                      <button
                        type="button"
                        className="btn ghost small-btn"
                        disabled={busy}
                        onClick={() => setConfirmRemoveId(null)}
                      >
                        Cancel
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="btn ghost small-btn"
                      disabled={busy}
                      onClick={() => setConfirmRemoveId(module.id)}
                    >
                      Remove
                    </button>
                  )}
                </div>
              )}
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
            {module.renderers.length > 0 && (
              <div className="module-renderers" aria-label={`${module.name} Project Workspace renderers`}>
                {module.renderers.map((renderer) => (
                  <span key={renderer.id} title={renderer.description || "Sandboxed Project Workspace renderer"}>
                    {renderer.name} · {renderer.extensions.map((value) => `.${value}`).join(", ")}
                  </span>
                ))}
              </div>
            )}
            <div className="module-actions">
              {module.actions.filter((action) => moduleActionAllowed(module, action)).map((action) => {
                const key = actionKey(module, action);
                const paths = picked[key] ?? [];
                const actionBusy = running === key;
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
                        <button type="button" className="btn ghost small-btn" disabled={busy} onClick={() => void choose(module, action)}>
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
                      <button type="button" className="btn primary" disabled={busy || !conversation} onClick={() => void run(module, action)}>
                        {actionBusy ? "Starting…" : "Run"}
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
          <button type="button" className="btn ghost" disabled={busy} onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}
