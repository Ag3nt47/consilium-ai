import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, IN_APP } from "./api";
import { CardReveal, nestedRevealStyle } from "./CardReveal";
import { CardWriting } from "./typed";
import { netrunnerNestedWritingDelay } from "./card-writing.mjs";
import {
  materialDownload,
  materialPreviewDocument,
  parseMaterial,
  type MaterialDocument,
} from "./materials.mjs";
import { openInWorkspace } from "./workspace-open";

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

const LIVE_FRAME_SANDBOX = "allow-forms allow-modals allow-popups allow-popups-to-escape-sandbox allow-same-origin allow-scripts";
const MATERIAL_PREVIEW_COLLAPSE_MS = 320;

/** For the browser demo. In the app a live site opens as a workspace pane, in a web view of its own. */
function LiveMaterialFrame({ material, className, title }: { material: MaterialDocument; className: string; title: string }) {
  return (
    <iframe
      className={className}
      title={title}
      sandbox={LIVE_FRAME_SANDBOX}
      referrerPolicy="no-referrer"
      loading="lazy"
      src={material.content}
    />
  );
}

function MaterialActions({ material, source, reveal, order, writing }: { material: MaterialDocument; source: string; reveal: boolean; order: number; writing: boolean }) {
  const [preview, setPreview] = useState(false);
  const [previewMounted, setPreviewMounted] = useState(false);
  const [inlineLive, setInlineLive] = useState(false);
  const [windowOpen, setWindowOpen] = useState(false);
  const [windowLive, setWindowLive] = useState(false);
  const [note, setNote] = useState("");
  const previewDocument = useMemo(() => materialPreviewDocument(material), [material]);
  const isLink = material.format === "link";

  useEffect(() => {
    if (!windowOpen) return;
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setWindowLive(false);
        setWindowOpen(false);
      }
    };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [windowOpen]);

  useEffect(() => {
    if (preview || !previewMounted) return;
    const timer = window.setTimeout(() => setPreviewMounted(false), MATERIAL_PREVIEW_COLLAPSE_MS);
    return () => window.clearTimeout(timer);
  }, [preview, previewMounted]);

  function togglePreview() {
    if (preview) {
      setPreview(false);
    } else {
      setPreviewMounted(true);
      setPreview(true);
    }
  }

  function openLive() {
    if (openInWorkspace(material.content, material.title)) {
      setWindowOpen(false);
      setNote("Opened in the workspace");
    } else {
      setNote("The workspace can't show this address. Use Open website.");
    }
  }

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
    <div className="material-card" data-reveal="module" data-reveal-nested="true"
      data-reveal-active={reveal ? "true" : undefined} style={nestedRevealStyle(order)}>
      <CardReveal>
        <div className="material-head">
          <span className="material-title"><CardWriting text={material.title} enabled={writing} delay={netrunnerNestedWritingDelay(order)} cursor /></span>
          <span className="material-format">{material.format}</span>
          <span className="material-actions">
            <button type="button" className="btn small-btn" data-chat-expands onClick={togglePreview}
              data-chat-hint={preview ? "Hide the preview in this chat." : isLink ? "Preview the link here without loading the site." : "Show a preview of this material here in chat."}>
              {preview ? "Hide preview" : isLink ? "Offline preview" : "Preview"}
            </button>
            <button type="button" className="btn small-btn" onClick={() => setWindowOpen(true)}
              data-chat-hint="Open this material in a larger preview window.">
              Open window
            </button>
            {isLink && <>
              <button type="button" className="btn small-btn" data-chat-expands={IN_APP ? undefined : true}
                data-chat-hint={IN_APP ? "Open the live website in the workspace beside the chat." : inlineLive ? "Unload the live website from this preview." : "Load the live website in this preview."}
                onClick={() => {
                  if (IN_APP) return openLive();
                  setInlineLive((loaded) => !loaded);
                  setPreviewMounted(true);
                  setPreview(true);
                }}>
                {inlineLive ? "Unload live" : "Load live"}
              </button>
              <button type="button" className="btn small-btn"
                data-chat-hint="Open the linked website in your browser."
                onClick={() => void api.openExternalUrl(material.content).catch((error) => setNote(`Couldn't open link: ${error}`))}>
                Open website
              </button>
            </>}
            <button type="button" className="btn small-btn" onClick={() => void exportMaterial()}>
              Export
            </button>
            <button type="button" className="btn small-btn copy" onClick={() => void copy()} data-chat-hint="Copy the source of this material.">
              Copy source
            </button>
          </span>
        </div>
        {note && <div className="material-note" role="status">{note}</div>}
        {isLink && <div className="material-link-summary">
          <span>{material.content}</span>
          <small>External content stays offline until you choose Load live{IN_APP ? ", which opens it in the workspace" : ""}.</small>
        </div>}
        <div className="chat-card-expansion" data-open={preview ? "true" : "false"} aria-hidden={!preview}>
          <div className="chat-card-expansion-inner" inert={!preview ? true : undefined}>
            {previewMounted && inlineLive && isLink ? (
              <LiveMaterialFrame
                className="material-preview material-live-frame"
                material={material}
                title={`Live website: ${material.title}`}
              />
            ) : previewMounted && (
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
        </div>
        {windowOpen && createPortal(
          <div className="material-window-backdrop" role="presentation" onMouseDown={(event) => {
            if (event.target === event.currentTarget) {
              setWindowLive(false);
              setWindowOpen(false);
            }
          }}>
            <section className="material-window" role="dialog" aria-modal="true" aria-label={material.title}>
              <header>
                <span className="material-title">{material.title}</span>
                <span className="material-format">{material.format}</span>
                {isLink && <button type="button" className="btn small-btn" onClick={() => (IN_APP ? openLive() : setWindowLive((loaded) => !loaded))}>
                  {windowLive ? "Unload live" : "Load live"}
                </button>}
                <button type="button" className="btn small-btn" autoFocus onClick={() => {
                  setWindowLive(false);
                  setWindowOpen(false);
                }}>Close</button>
              </header>
              {windowLive && isLink ? (
                <LiveMaterialFrame
                  className="material-window-preview material-live-frame"
                  material={material}
                  title={`Live window: ${material.title}`}
                />
              ) : (
                <iframe
                  className="material-window-preview"
                  title={`Window: ${material.title}`}
                  sandbox=""
                  referrerPolicy="no-referrer"
                  srcDoc={previewDocument}
                />
              )}
            </section>
          </div>,
          document.body,
        )}
      </CardReveal>
    </div>
  );
}

/** A closed material/strata fence. Invalid payloads stay inert and show a bounded error card. */
export function MaterialCard({ source, reveal = false, order = 0, writing = false }: { source: string; reveal?: boolean; order?: number; writing?: boolean }) {
  const parsed = useMemo(() => parseMaterial(source), [source]);
  const [copied, setCopied] = useState(false);
  if (parsed.ok) return <MaterialActions material={parsed.material} source={source} reveal={reveal} order={order} writing={writing} />;
  const copy = () => {
    void navigator.clipboard.writeText(source).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    }).catch(() => undefined);
  };
  return (
    <div className="material-card material-invalid" role="group" aria-label="Invalid generative material"
      data-reveal="module" data-reveal-nested="true" data-reveal-active={reveal ? "true" : undefined} style={nestedRevealStyle(order)}>
      <CardReveal>
        <div className="material-head">
          <span className="material-title">Material couldn't be previewed</span>
          <button type="button" className="btn small-btn copy" onClick={copy} data-chat-hint="Copy the source of this material.">
            {copied ? "✓ Copied" : "Copy source"}
          </button>
        </div>
        <div className="material-error" role="alert"><CardWriting text={parsed.error} enabled={writing} delay={netrunnerNestedWritingDelay(order)} cursor /></div>
      </CardReveal>
    </div>
  );
}
