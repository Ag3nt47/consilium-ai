import { api } from "./api";
import type { MapData } from "./genui.mjs";
import { workspaceMapEmbedUrl } from "./workspace-state.mjs";

/**
 * A map inside a chat card. The address is built here from the widget's checked latitude,
 * longitude and zoom, the same way the workspace builds its map pane's: an AI never supplies it.
 * The frame is sandboxed like the workspace's and loads only when the card nears the screen.
 */
export default function WidgetMap({ data, title }: { data: MapData; title: string }) {
  const outside = `https://www.openstreetmap.org/?mlat=${data.latitude}&mlon=${data.longitude}#map=${data.zoom}/${data.latitude}/${data.longitude}`;
  return (
    <div className="genui-map">
      <iframe title={`Map: ${title}`} loading="lazy" sandbox="allow-scripts allow-same-origin" referrerPolicy="no-referrer" src={workspaceMapEmbedUrl(data)} />
      <div className="genui-map-bar">
        <span>{data.label ? `${data.label} · ` : ""}{data.latitude}, {data.longitude} · OpenStreetMap</span>
        <button type="button" className="genui-source-toggle" onClick={() => void api.openExternalUrl(outside).catch(() => undefined)}>Open in browser</button>
      </div>
    </div>
  );
}
