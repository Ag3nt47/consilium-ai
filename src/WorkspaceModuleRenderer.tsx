import { useEffect, useMemo, useRef, useState } from "react";
import { api, type ModuleRenderer, type ProjectWorkspacePreview } from "./api";

const RENDERER_CSP = "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; navigate-to 'none'";
const READY_TYPE = "consilium-workspace-renderer-ready";

function protectedDocument(document: string, nonce: string) {
  // Place these directives before any module markup, including scripts preceding its <head>.
  const guard = `<meta http-equiv="Content-Security-Policy" content="${RENDERER_CSP}"><meta name="referrer" content="no-referrer">`;
  const handshake = `<script>window.addEventListener("load",()=>parent.postMessage({type:"${READY_TYPE}",nonce:"${nonce}"},"*"),{once:true});</script>`;
  const body = document.replace(/^\uFEFF?\s*<!doctype html\s*>/i, "");
  return `<!doctype html>${guard}${handshake}${body}`;
}

function GuardedRenderer({ renderer, moduleName, preview, url, extension }: {
  renderer: ModuleRenderer; moduleName: string; preview: ProjectWorkspacePreview; url: string; extension: string;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [nonce] = useState(() => crypto.randomUUID().replaceAll("-", ""));
  const name = `consilium-workspace-module-renderer-${nonce}`;
  const [source, setSource] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const document = useMemo(() => protectedDocument(renderer.document, nonce), [renderer.document, nonce]);

  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const deadline = Date.now() + 2500;
    const abort = new AbortController();
    let delivered = false;
    const fail = (reason: unknown) => {
      if (live) {
        setError(reason instanceof Error ? reason.message : String(reason));
        void api.projectWorkspaceReleaseModule?.(name).catch(() => {});
      }
    };
    const probe = async () => {
      try {
        const guard = await api.projectWorkspaceModuleGuard(name);
        if (!live) return;
        if (!guard.supported) throw new Error("Native module navigation isolation is unavailable on this computer.");
        if (guard.ready) {
          const moduleSource = await api.projectWorkspaceModuleSource(name, document);
          if (live) setSource(moduleSource);
          else if (!frame.current) void api.projectWorkspaceReleaseModule?.(name).catch(() => {});
        }
        else if (Date.now() < deadline) timer = setTimeout(() => void probe(), 100);
        else throw new Error("The native navigation guard could not attach to the module frame.");
      } catch (reason) { fail(reason); }
    };
    const receive = async (event: MessageEvent) => {
      const recipient = frame.current?.contentWindow;
      if (!live || delivered || !recipient || event.source !== recipient || event.origin !== "null"
        || event.data?.type !== READY_TYPE || event.data?.nonce !== nonce || !url) return;
      delivered = true;
      try {
        // The frame is opaque. Only a once-armed, natively navigation-guarded frame with this
        // document's unique handshake can receive bytes, never an arbitrary onLoad destination.
        if (!(await api.projectWorkspaceModuleGuard(name)).ready) throw new Error("Module navigation isolation was lost.");
        if (!live) return;
        const response = await fetch(url, { cache: "no-store", signal: abort.signal });
        if (!response.ok) throw new Error(`Could not read the project file (${response.status}).`);
        const bytes = await response.arrayBuffer();
        if (!live || frame.current?.contentWindow !== recipient) return;
        if (!(await api.projectWorkspaceModuleGuard(name)).ready) throw new Error("Module navigation isolation was lost.");
        if (!live || frame.current?.contentWindow !== recipient) return;
        recipient.postMessage({
          type: "consilium-workspace-render", version: 1,
          file: { name: preview.name, extension, size: bytes.byteLength, revision: preview.file_revision },
          bytes,
        }, "*", [bytes]);
      } catch (reason) { fail(reason); }
    };
    window.addEventListener("message", receive);
    void probe();
    return () => {
      live = false;
      clearTimeout(timer);
      abort.abort();
      window.removeEventListener("message", receive);
      // StrictMode may replay effects while retaining the same DOM frame. Release native state
      // once the frame is actually gone, including late stage completions after unmount.
      setTimeout(() => {
        if (!frame.current) void api.projectWorkspaceReleaseModule?.(name).catch(() => {});
      }, 0);
    };
  }, [name, nonce, url, extension, preview.name, preview.file_revision, document]);

  if (error) return <div className="workspace-renderer-error" role="alert"><b>Module renderer unavailable.</b><span>{error}</span></div>;
  return (
    <div className="workspace-module-renderer">
      <span className="workspace-renderer-credit">{renderer.name} · {moduleName}</span>
      {!source && <span className="workspace-model-help">Preparing an isolated renderer…</span>}
      <iframe
        ref={frame}
        name={name}
        title={`${renderer.name}: ${preview.name}`}
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        src={source ?? "about:blank"}
      />
    </div>
  );
}

export default function WorkspaceModuleRenderer({ preview, url }: { preview: ProjectWorkspacePreview; url: string }) {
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
      setError(null);
    }).catch((reason) => { if (live) setError(String(reason)); });
    return () => { live = false; };
  }, [extension]);

  if (error) return <div className="workspace-renderer-error" role="alert"><b>Module renderer unavailable.</b><span>{error}</span></div>;
  if (!renderer?.extensions.includes(extension)) {
    return (
      <div className="workspace-module-missing">
        <b>No renderer Module claims .{extension || "this"} files.</b>
        <span>Install a signed Module with a <code>sandboxed-html</code> renderer. STEP support stays optional so Consilium does not ship OpenCascade WASM to every computer.</span>
        <small>Module preview requires native navigation isolation. The renderer receives only this file's bytes through <code>postMessage</code>.</small>
      </div>
    );
  }
  return <GuardedRenderer key={`${renderer.id}:${preview.path}:${preview.revision}:${url}`} {...{ renderer, moduleName, preview, url, extension }} />;
}
