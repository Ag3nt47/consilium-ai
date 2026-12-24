import { useState } from "react";
import { api } from "./api";
import { workspaceMapEmbedUrl, type WorkspaceTarget } from "./workspace-state.mjs";

// A web page runs as its own site inside the frame, which is what lets it keep a sign-in and its
// own storage. That is safe only because the address is never Consilium's own or a project file's:
// `workspaceAddress` accepts https alone and refuses every localhost name. The page has no access
// to Consilium, cannot move the app's window to another address (no allow-top-navigation), and
// starts no downloads. Project HTML previews in ProjectWorkspace.tsx never get this sandbox.
const WEB_PANE_SANDBOX = "allow-forms allow-modals allow-pointer-lock allow-popups allow-popups-to-escape-sandbox allow-same-origin allow-scripts";

/** A web page or a map: the two things a pane shows that are not project files. */
export default function WorkspaceAddressPane({ target, title, hidden }: { target: Exclude<WorkspaceTarget, { kind: "file" }>; title: string; hidden: boolean }) {
  const [reloads, setReloads] = useState(0);
  const address = target.kind === "web" ? target.url : workspaceMapEmbedUrl(target);
  const outside = target.kind === "web"
    ? target.url
    : `https://www.openstreetmap.org/?mlat=${target.latitude}&mlon=${target.longitude}#map=${target.zoom}/${target.latitude}/${target.longitude}`;
  return (
    <div className="project-workspace-address-pane">
      <div className="project-workspace-address-bar">
        <span title={address}>{target.kind === "web" ? target.url : `OpenStreetMap · ${target.latitude}, ${target.longitude} · zoom ${target.zoom}`}</span>
        <button type="button" className="link" onClick={() => setReloads((count) => count + 1)}>Reload</button>
        <button type="button" className="link" title="Open this in your normal browser"
          onClick={() => void api.openExternalUrl(outside).catch(() => undefined)}>Open in browser</button>
      </div>
      {/* Not drawn while its pane is hidden, so a page or game in a background pane stops running. */}
      {!hidden && (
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
      )}
      {target.kind === "web" && (
        <small className="project-workspace-address-note">
          Blank? Some sites refuse to be shown inside another app. Use Open in browser for those.
        </small>
      )}
    </div>
  );
}
