import { useEffect, useMemo, useRef, useState } from "react";
import { api, type ModuleRenderer, type ProjectWorkspacePreview } from "./api";

const RENDERER_CSP = "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; navigate-to 'none'";

function protectedDocument(document: string) {
  const guard = `<meta http-equiv="Content-Security-Policy" content="${RENDERER_CSP}"><meta name="referrer" content="no-referrer">`;
  const lower = document.toLowerCase();
  const head = lower.indexOf("<head");
  const end = head >= 0 ? lower.indexOf(">", head) : -1;
  return end >= 0 ? `${document.slice(0, end + 1)}${guard}${document.slice(end + 1)}` : `${guard}${document}`;
}

export default function WorkspaceModuleRenderer({ preview }: { preview: ProjectWorkspacePreview }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [renderer, setRenderer] = useState<ModuleRenderer | null>(null);
  const [moduleName, setModuleName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const extension = preview.path.split(".").pop()?.toLowerCase() ?? "";

  useEffect(() => {
    let live = true;
    api.modulesCatalog().then((catalog) => {
      if (!live) return;
      for (const module of catalog.modules) {
        const match = module.renderers.find((candidate) => candidate.extensions.includes(extension));
        if (match) {
          setRenderer(match);
          setModuleName(module.name);
          setError(null);
          return;
        }
      }
      setRenderer(null);
      setModuleName("");
    }).catch((reason) => { if (live) setError(String(reason)); });
    return () => { live = false; };
  }, [extension]);

  const document = useMemo(() => renderer ? protectedDocument(renderer.document) : "", [renderer]);
  const deliver = async () => {
    if (!renderer || !frame.current?.contentWindow || !preview.url) return;
    try {
      const response = await fetch(`${preview.url}?revision=${preview.revision}`, { cache: "no-store" });
      if (!response.ok) throw new Error(`Could not read the project file (${response.status}).`);
      const bytes = await response.arrayBuffer();
      frame.current.contentWindow.postMessage({
        type: "consilium-workspace-render",
        version: 1,
        file: { name: preview.name, extension, size: bytes.byteLength, revision: preview.file_revision },
        bytes,
      }, "*", [bytes]);
      setError(null);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  if (error) return <div className="workspace-renderer-error" role="alert"><b>Module renderer unavailable.</b><span>{error}</span></div>;
  if (!renderer) {
    return (
      <div className="workspace-module-missing">
        <b>No renderer Module claims .{extension || "this"} files.</b>
        <span>Install a signed Module with a <code>sandboxed-html</code> renderer. STEP support stays optional so Consilium does not ship OpenCascade WASM to every computer.</span>
        <small>The renderer receives only this file's bytes through <code>postMessage</code>; network, Tauri, processes, nested frames, workers, and navigation remain blocked.</small>
      </div>
    );
  }
  return (
    <div className="workspace-module-renderer">
      <span className="workspace-renderer-credit">{renderer.name} · {moduleName}</span>
      <iframe
        ref={frame}
        key={`${renderer.id}:${preview.revision}`}
        title={`${renderer.name}: ${preview.name}`}
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        srcDoc={document}
        onLoad={() => void deliver()}
      />
    </div>
  );
}
