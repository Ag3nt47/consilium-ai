import { useContext, useState } from "react";
import { api, IN_APP } from "./api";
import { WorkspaceCardOpen } from "./WorkspaceCardOpen";
import type { MapData } from "./genui.mjs";
import { workspaceMapEmbedUrl } from "./workspace-state.mjs";

/**
 * A map inside a chat card. The address is built here from the widget's checked latitude,
 * longitude and zoom, the same way the workspace builds its map pane's: an AI never supplies it.
 * Keep the coordinates local until the reader chooses to share them with OpenStreetMap.
 */
export default function WidgetMap({ data, title }: { data: MapData; title: string }) {
  // WidgetCard parses a new object for each source. A replacement must never get a
  // live frame, even for the first render before an effect could clear old consent.
  const [loaded, setLoaded] = useState<MapData | null>(null);
  const live = loaded === data;
  if (loaded && !live) setLoaded(null);
  const open = useContext(WorkspaceCardOpen);
  const [failed, setFailed] = useState(false);
  function load() {
    if (!IN_APP) return setLoaded(live ? null : data);
    // A decimal point within a metre of zero must not turn into an exponent in a pane key.
    const point = [data.latitude, data.longitude].map((angle) => Number(angle.toFixed(6)));
    setFailed(!open?.(`map:${point.join(",")},${data.zoom}`, title));
  }
  const outside = `https://www.openstreetmap.org/?mlat=${data.latitude}&mlon=${data.longitude}#map=${data.zoom}/${data.latitude}/${data.longitude}`;
  return (
    <div className="genui-map">
      <div>{data.label ? `${data.label} · ` : ""}{data.latitude}, {data.longitude} · Zoom {data.zoom}</div>
      <small>Loading this map or opening it in a browser shares these coordinates with OpenStreetMap.{IN_APP && " The live map opens in Project Workspace."}</small>
      {failed && <small role="status">Couldn’t open this map in the current workspace. Try Open in browser.</small>}
      <div className="genui-map-bar">
        <button type="button" className="btn small-btn" aria-expanded={IN_APP ? undefined : live} onClick={load}>
          {live ? "Unload map" : "Load live map"}
        </button>
        <button type="button" className="genui-source-toggle" onClick={() => void api.openExternalUrl(outside).catch(() => undefined)}>Open in browser</button>
      </div>
      {!IN_APP && live && <iframe title={`Map: ${title}`} loading="lazy" sandbox="allow-scripts allow-same-origin" referrerPolicy="no-referrer" src={workspaceMapEmbedUrl(data)} />}
    </div>
  );
}
