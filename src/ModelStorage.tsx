import { useCallback, useEffect, useRef, useState } from "react";
import { api, type ArchivedModel, type ModelTransferReport } from "./api";
import type { ArchiveCard } from "./council-groups.mjs";

type Action = "Move" | "Restore" | "Redownload";
type Request = { action: Action; model: string; folder: string; after?: () => void };

const size = (bytes: number) => `${(bytes / 2 ** 30).toFixed(2)} GiB`;

/** The UI and the CLI share the local receipts. Reading them never wakes the archive drive. */
export function useModelStorage(refreshAgents: () => Promise<void>) {
  const [archives, setArchives] = useState<ArchivedModel[]>([]);
  const [request, setRequest] = useState<Request | null>(null);
  const [error, setError] = useState("");
  const revision = useRef(0);
  const refresh = useCallback(async () => {
    const token = ++revision.current;
    try {
      const saved = await api.archivedModels();
      if (token === revision.current) {
        setArchives(saved);
        setError("");
      }
    } catch (e) {
      if (token === revision.current) setError(String(e));
    }
  }, []);
  useEffect(() => {
    void refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);

  async function move(model: string, after?: () => void) {
    const folder = await api.pickModelDrive();
    if (folder) setRequest({ action: "Move", model, folder, after });
  }
  function recover(item: ArchivedModel, action: "Restore" | "Redownload") {
    setRequest({ action, model: item.model, folder: item.folder });
  }
  const dialog = request && <TransferDialog request={request} close={() => setRequest(null)}
    onComplete={() => { void refresh(); void refreshAgents(); request.after?.(); }} />;
  return { archives, move, recover, dialog, error, refresh };
}

export type Recovery = ReturnType<typeof useModelStorage>["recover"];

export function ArchiveActions({ item, recover }: { item: ArchiveCard; recover: Recovery }) {
  return <div className="model-card-actions">
    <button type="button" className="link" onClick={() => recover(item, "Restore")}
      aria-label={`Restore ${item.name} from ${item.folder}`}>Restore</button>
    {!item.red_team && <button type="button" className="link" onClick={() => recover(item, "Redownload")}
      aria-label={`Redownload ${item.name} from Ollama`}>Redownload</button>}
  </div>;
}

export function ArchivedLocals({ items, recover, divider }: { items: ArchiveCard[]; recover: Recovery; divider: boolean }) {
  const locals = items.filter((item) => !item.red_team);
  if (!locals.length) return null;
  return <>
    {divider && <div className="council-divider" role="group" aria-label="Local AIs">
      <span className="council-divider-label">Local AIs</span>
    </div>}
    <div className="archived-models" aria-label="Archived local AIs" role="group">
      {locals.map((item) => <div key={item.model} className="model-storage-card">
        <strong title={item.model}>{item.name}</strong>
        <small className="muted">Off · {size(item.bytes)} · Archived on {item.folder}</small>
        <ArchiveActions item={item} recover={recover} />
      </div>)}
    </div>
  </>;
}

function TransferDialog({ request, close, onComplete }: { request: Request; close: () => void; onComplete: () => void }) {
  const { action, folder, model } = request;
  const download = action === "Redownload";
  const restore = action === "Restore";
  const ref = useRef<HTMLDialogElement>(null);
  const [preview, setPreview] = useState<ModelTransferReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState("");
  useEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    let active = true;
    if (!download) {
      api.archiveModel(model, folder, restore, false)
        .then((report) => { if (active) setPreview(report); })
        .catch((e) => { if (active) setError(String(e)); });
    }
    return () => { active = false; dialog.close(); };
  }, [download, folder, model, restore]);

  async function apply() {
    if (busy || done || (!download && !preview)) return;
    setBusy(true);
    setError("");
    try {
      const message = download
        ? await api.redownloadModel(model)
        : (await api.archiveModel(model, folder, restore, true)).message;
      setDone(message);
      onComplete();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return <dialog ref={ref} className="modal model-transfer" aria-labelledby="transfer-heading"
    onCancel={(e) => { e.preventDefault(); if (!busy) close(); }} onKeyDown={(e) => e.stopPropagation()}>
    <h2 id="transfer-heading">{action} {model}</h2>
    {download ? <p>Download this tag from the Ollama registry. Its current version may differ from the archive on {folder}. The archive stays intact.</p>
      : preview ? <>
          <strong>{size(preview.bytes)} · {preview.folder}</strong>
          {!done && <p>{preview.message}</p>}
        </> : !error && <p role="status">Checking files and available space…</p>}
    {busy && <p role="status">{download ? "Downloading from Ollama…" : "Copying and verifying files…"} Keep the drive connected.</p>}
    {error && <p className="error" role="alert">{error}</p>}
    {done && <p role="status">{done}</p>}
    <div className="row end">
      <button type="button" className="btn ghost" disabled={busy} onClick={close}>{done || error ? "Close" : "Cancel"}</button>
      {!done && (download || preview) && <button type="button" className="btn primary" disabled={busy} onClick={() => void apply()}>{action}</button>}
    </div>
  </dialog>;
}
