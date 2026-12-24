import { useState } from "react";
import { api, IN_APP } from "./api";
import type { MapData } from "./genui.mjs";
import { openInWorkspace } from "./workspace-open";
import { workspaceMapEmbedUrl } from "./workspace-state.mjs";

/**
 * A map inside a chat card. The address is built here from the widget's checked latitude,
 * longitude and zoom, the same way the workspace builds its map pane's: an AI never supplies it.
 * In the app the live map opens as a workspace pane; the frame here is for the browser demo and is
 * sandboxed like the workspace's. Loading it tells OpenStreetMap which place is being
 * looked at, so, like a link in a material, it stays offline until the person asks for it.
 */
export default function WidgetMap({ data, title }: { data: MapData; title: string }) {
  const [live, setLive] = useState(false);
  const outside = `https://www.openstreetmap.org/?mlat=${data.latitude}&mlon=${data.longitude}#map=${data.zoom}/${data.latitude}/${data.longitude}`;
  const load = () => {
    // Six decimals is about 10 cm, and keeps a tiny number from being written as 1e-7.
    const point = [data.latitude, data.longitude].map((degrees) => Number(degrees.toFixed(6)));
    if (IN_APP) openInWorkspace(`map:${point.join(",")},${data.zoom}`, title);
    else setLive(true);
  };
  return (
    <div className="genui-map">
      {live ? <iframe title={`Map: ${title}`} loading="lazy" sandbox="allow-scripts allow-same-origin" referrerPolicy="no-referrer" src={workspaceMapEmbedUrl(data)} /> : (
        <div className="genui-map-offline">
          <button type="button" className="btn small-btn" onClick={load}>Load live map</button>
          <small>Nothing is loaded until you choose this. The map comes from openstreetmap.org{IN_APP ? " and opens in the workspace" : ""}.</small>
        </div>
      )}
      <div className="genui-map-bar">
        <span>{data.label ? `${data.label} · ` : ""}{data.latitude}, {data.longitude} · OpenStreetMap</span>
        {live && <button type="button" className="genui-source-toggle" onClick={() => setLive(false)}>Unload</button>}
        <button type="button" className="genui-source-toggle" onClick={() => void api.openExternalUrl(outside).catch(() => undefined)}>Open in browser</button>
      </div>
    </div>
  );
}
