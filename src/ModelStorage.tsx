import { useCallback, useEffect, useRef, useState } from "react";
import { api, type ArchivedModel, type ModelTransferReport } from "./api";
import type { ArchiveCard } from "./council-groups.mjs";
import { TransferMark, type TransferState } from "./TransferMark";

type Action = "Move" | "Restore" | "Redownload";
type Request = { action: Action; model: string; folder: string; after?: () => void };
type Download = { state: "downloading" | "failed" | "installed"; detail: string };
export type TransferFor = (model: string) => TransferState | undefined;

// Match the same Ollama aliases as councilGroups, without merging distinct tags.
const modelKey = (model: string) => model.trim().toLowerCase()
  .replace(/^registry\.ollama\.ai\//, "").replace(/^library\//, "").replace(/:latest$/, "");

const size = (bytes: number) => `${(bytes / 2 ** 30).toFixed(2)} GiB`;

/** The UI and the CLI share the local receipts. Reading them never wakes the archive drive. */
export function useModelStorage(refreshAgents: () => Promise<void>) {
  const [archives, setArchives] = useState<ArchivedModel[]>([]);
  const [request, setRequest] = useState<Request | null>(null);
  const [error, setError] = useState("");
  const [downloads, setDownloads] = useState(() => new Map<string, Download>());
  const pending = useRef(new Set<string>());
  const transferFor: TransferFor = (model) => downloads.get(modelKey(model))?.state;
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

  function update(model: string, value?: Download) {
    setDownloads(previous => {
      const next = new Map(previous);
      if (value) next.set(modelKey(model), value);
      else next.delete(modelKey(model));
      return next;
    });
  }
  // The native call resolves only after Ollama and the local store confirm the tag.
  // Keep the operation here so hiding the dialog never loses its eventual result.
  async function redownload(model: string) {
    const key = modelKey(model);
    if (pending.current.has(key)) return;
    pending.current.add(key);
    update(model, { state: "downloading", detail: `Downloading ${model} from Ollama…` });
    try {
      const detail = await api.redownloadModel(model);
      update(model, { state: "installed", detail });
    } catch (e) {
      update(model, { state: "failed", detail: String(e) });
      return;
    } finally {
      pending.current.delete(key);
    }
    void refresh();
    void refreshAgents();
  }
  async function move(model: string, after?: () => void) {
    if (pending.current.has(modelKey(model))) return;
    const folder = await api.pickModelDrive();
    if (folder) setRequest({ action: "Move", model, folder, after });
  }
  function recover(item: ArchivedModel, action: "Restore" | "Redownload") {
    if (pending.current.has(modelKey(item.model)) && action !== "Redownload") return;
    setRequest({ action, model: item.model, folder: item.folder });
  }
  const dialog = request && <TransferDialog request={request} close={() => setRequest(null)}
    transfer={downloads.get(modelKey(request.model))} redownload={redownload}
    onComplete={() => { update(request.model); void refresh(); void refreshAgents(); request.after?.(); }} />;
  return { archives, move, recover, dialog, error, refresh, transferFor };
}

export type Recovery = ReturnType<typeof useModelStorage>["recover"];

export function ArchiveActions({ item, recover, state }: { item: ArchiveCard; recover: Recovery; state?: TransferState }) {
  return <div className="model-card-actions">
    <button type="button" className="link" disabled={state === "downloading"} onClick={() => recover(item, "Restore")}
      aria-label={`Restore ${item.name} from ${item.folder}`}>Restore</button>
    {!item.red_team && <button type="button" className="link" onClick={() => recover(item, "Redownload")}
      aria-label={state === "downloading" ? `Show download for ${item.name}` : `Redownload ${item.name} from Ollama`}>
      {state === "downloading" ? "Show download" : "Redownload"}</button>}
  </div>;
}

export function ArchivedLocals({ items, recover, divider, transferFor }: {
  items: ArchiveCard[]; recover: Recovery; divider: boolean; transferFor?: TransferFor;
}) {
  const locals = items.filter((item) => !item.red_team);
  if (!locals.length) return null;
  return <>
    {divider && <div className="council-divider" role="group" aria-label="Local AIs">
      <span className="council-divider-label">Local AIs</span>
    </div>}
    <div className="archived-models" aria-label="Archived local AIs" role="group">
      {locals.map((item) => <div key={item.model} className="model-storage-card">
        <strong title={item.model}>{item.name} <TransferMark state={transferFor?.(item.model)} /></strong>
        <small className="muted">Off · {size(item.bytes)} · Archived on {item.folder}</small>
        <ArchiveActions item={item} recover={recover} state={transferFor?.(item.model)} />
      </div>)}
    </div>
  </>;
}

function TransferDialog({ request, close, onComplete, transfer, redownload }: {
  request: Request; close: () => void; onComplete: () => void;
  transfer?: Download; redownload: (model: string) => Promise<void>;
}) {
  const { action, folder, model } = request;
  const download = action === "Redownload";
  const restore = action === "Restore";
  const ref = useRef<HTMLDialogElement>(null);
  const [preview, setPreview] = useState<ModelTransferReport | null>(null);
  const [copying, setBusy] = useState(false);
  const [copyError, setError] = useState("");
  const [copied, setDone] = useState("");
  const busy = download ? transfer?.state === "downloading" : copying;
  const error = download && transfer?.state === "failed" ? transfer.detail : copyError;
  const done = download && transfer?.state === "installed" ? transfer.detail : copied;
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
    if (download) return redownload(model);
    setBusy(true);
    setError("");
    try {
      const { message } = await api.archiveModel(model, folder, restore, true);
      setDone(message);
      onComplete();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return <dialog ref={ref} className="modal model-transfer" aria-labelledby="transfer-heading"
    onCancel={(e) => { e.preventDefault(); if (!busy || download) close(); }} onKeyDown={(e) => e.stopPropagation()}>
    <h2 id="transfer-heading">{action} {model} {download && <TransferMark state={transfer?.state} detail={transfer?.detail} />}</h2>
    {download ? <p>Download this tag from the Ollama registry. Its current version may differ from the archive on {folder}. The archive stays intact.</p>
      : preview ? <>
          <strong>{size(preview.bytes)} · {preview.folder}</strong>
          {!done && <p>{preview.message}</p>}
        </> : !error && <p role="status">Checking files and available space…</p>}
    {busy && <p role="status">{download ? "Downloading from Ollama… You can hide this dialog while the download continues."
      : "Copying and verifying files… Keep the drive connected."}</p>}
    {error && <p className="error" role="alert">{error}</p>}
    {done && <p role="status">{done}</p>}
    <div className="row end">
      <button type="button" className="btn ghost" disabled={busy && !download} onClick={close}>
        {download && busy ? "Hide" : done || error ? "Close" : "Cancel"}</button>
      {!done && (download || preview) && <button type="button" className="btn primary" disabled={busy} onClick={() => void apply()}>{action}</button>}
    </div>
  </dialog>;
}
