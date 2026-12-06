import { useMemo, useState } from "react";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, IN_APP } from "./api";
import {
  materialDownload,
  materialPreviewDocument,
  parseMaterial,
  type MaterialDocument,
} from "./materials.mjs";

function browserDownload(filename: string, mime: string, content: string) {
  const url = URL.createObjectURL(new Blob([content], { type: mime }));
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 0);
}

function extension(filename: string): string {
  return filename.split(".").pop() ?? "txt";
}

function MaterialActions({ material, source }: { material: MaterialDocument; source: string }) {
  const [preview, setPreview] = useState(false);
  const [note, setNote] = useState("");
  const previewDocument = useMemo(() => materialPreviewDocument(material), [material]);

  async function copy() {
    try {
      await navigator.clipboard.writeText(source);
      setNote("Copied source");
    } catch (error) {
      setNote(`Couldn't copy: ${error}`);
    }
  }

  async function exportMaterial() {
    const download = materialDownload(material);
    try {
      if (!IN_APP) {
        browserDownload(download.filename, download.mime, download.content);
        setNote(`Downloaded ${download.filename}`);
        return;
      }
      const path = await saveDialog({
        title: `Export ${material.title}`,
        defaultPath: download.filename,
        filters: [{ name: `${material.format.toUpperCase()} material`, extensions: [extension(download.filename)] }],
      });
      if (!path) return;
      await api.saveMaterial(path, download.content);
      setNote(`Saved ${download.filename}`);
    } catch (error) {
      setNote(`Couldn't export: ${error}`);
    }
  }

  return (
    <div className="material-card">
      <div className="material-head">
        <span className="material-title">{material.title}</span>
        <span className="material-format">{material.format}</span>
        <span className="material-actions">
          <button type="button" className="btn small-btn" onClick={() => setPreview((shown) => !shown)}>
            {preview ? "Hide preview" : "Preview"}
          </button>
          <button type="button" className="btn small-btn" onClick={() => void exportMaterial()}>
            Export
          </button>
          <button type="button" className="btn small-btn copy" onClick={() => void copy()}>
            Copy source
          </button>
        </span>
      </div>
      {note && <div className="material-note" role="status">{note}</div>}
      {preview && (
        <iframe
          className="material-preview"
          title={`Preview: ${material.title}`}
          sandbox=""
          referrerPolicy="no-referrer"
          loading="lazy"
          srcDoc={previewDocument}
          style={{ height: `${material.height}px` }}
        />
      )}
    </div>
  );
}

/** A closed material/strata fence. Invalid payloads stay inert and show a bounded error card. */
export function MaterialCard({ source }: { source: string }) {
  const parsed = useMemo(() => parseMaterial(source), [source]);
  const [copied, setCopied] = useState(false);
  if (parsed.ok) return <MaterialActions material={parsed.material} source={source} />;
  const copy = () => {
    void navigator.clipboard.writeText(source).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    }).catch(() => undefined);
  };
  return (
    <div className="material-card material-invalid" role="group" aria-label="Invalid generative material">
      <div className="material-head">
        <span className="material-title">Material couldn't be previewed</span>
        <button type="button" className="btn small-btn copy" onClick={copy}>{copied ? "✓ Copied" : "Copy source"}</button>
      </div>
      <div className="material-error" role="alert">{parsed.error}</div>
    </div>
  );
}
