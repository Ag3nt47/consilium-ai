import { useState } from "react";
import { api, IN_APP } from "./api";
import WebPageView from "./WebPageView";
import { workspaceMapEmbedUrl, type WorkspaceTarget } from "./workspace-state.mjs";

// In the app a web page gets a web view of its own (WebPageView). The frame below is for maps, and
// for web pages on Linux and in the browser demo.
// A web page runs as its own site inside the frame, which is what lets it keep a sign-in and its
// own storage. That is safe only because the address is never Consilium's own or a project file's:
// `workspaceAddress` accepts https alone and refuses every localhost name. The page has no access
// to Consilium, cannot move the app's window to another address (no allow-top-navigation), and
// starts no downloads. Project HTML previews in ProjectWorkspace.tsx never get this sandbox.
const WEB_PANE_SANDBOX = "allow-forms allow-modals allow-pointer-lock allow-popups allow-popups-to-escape-sandbox allow-same-origin allow-scripts";

/** A web page or a map: the two things a pane shows that are not project files. */
export default function WorkspaceAddressPane({ conversation, target, title, hidden }: {
  conversation: string;
  target: Exclude<WorkspaceTarget, { kind: "file" }>;
  title: string;
  hidden: boolean;
}) {
  const [reloads, setReloads] = useState(0);
  const [current, setCurrent] = useState<string | null>(null);
  const [framed, setFramed] = useState(!IN_APP);
  const [sharing, setSharing] = useState(false);
  const [shareStatus, setShareStatus] = useState<string | null>(null);
  const address = target.kind === "web" ? target.url : workspaceMapEmbedUrl(target);
  // Where the page is now, which is not always where the pane was opened.
  const shown = target.kind === "web" ? current ?? target.url : address;
  const outside = target.kind === "web"
    ? shown
    : `https://www.openstreetmap.org/?mlat=${target.latitude}&mlon=${target.longitude}#map=${target.zoom}/${target.latitude}/${target.longitude}`;
  const frame = (
    <iframe
      key={reloads}
      className="project-workspace-address-frame"
      title={title}
      name="consilium-workspace-address"
      sandbox={WEB_PANE_SANDBOX}
      allow="fullscreen; gamepad; autoplay"
      referrerPolicy="no-referrer"
      src={address}
    />
  );
  const own = target.kind === "web" && !framed;
  // Share the starting site's home, independent of any sign-in redirects or current navigation.
  const site = target.kind === "web" ? `${new URL(target.url).origin}/` : null;
  return (
    <div className="project-workspace-address-pane">
      <div className="project-workspace-address-bar">
        {own && <button type="button" className="link" onClick={() => void api.webPaneGo(address, "back").catch(() => undefined)}>Back</button>}
        <span title={shown}>{target.kind === "web" ? shown : `OpenStreetMap · ${target.latitude}, ${target.longitude} · zoom ${target.zoom}`}</span>
        <button type="button" className="link" onClick={() => {
          if (own) void api.webPaneGo(address, "reload").catch(() => undefined);
          else setReloads((count) => count + 1);
        }}>Reload</button>
        <button type="button" className="link" title="Open this in your normal browser"
          onClick={() => void api.openExternalUrl(outside).catch(() => undefined)}>Open in browser</button>
        {IN_APP && site && (
          <button type="button" className="link" disabled={sharing}
            title={`Share ${site} in this conversation. Each computer signs in separately.`}
            onClick={() => {
              setSharing(true);
              setShareStatus(null);
              void api.projectWorkspaceShareSite(conversation, site).then(() => {
                setShareStatus("Site link added to this conversation.");
              }).catch((error) => setShareStatus(String(error))).finally(() => setSharing(false));
            }}>{sharing ? "Sharing…" : "Share site"}</button>
        )}
      </div>
      {shareStatus && <small className="project-workspace-address-note" role="status">{shareStatus}</small>}
      {/* Not drawn while its pane is hidden, so a page or game in a background pane stops running. */}
      {!hidden && (target.kind === "web"
        ? <WebPageView url={address} onAddress={setCurrent} onFramed={setFramed} fallback={frame} />
        : frame)}
      {target.kind === "web" && framed && (
        <small className="project-workspace-address-note">
          Blank? Some sites refuse to be shown inside another app. Use Open in browser for those.
        </small>
      )}
    </div>
  );
}
