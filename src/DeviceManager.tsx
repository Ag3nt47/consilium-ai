import { useState, type ReactNode } from "react";
import type { LinkPeer, LinkStatus } from "./api";
import { linkSummary, type DeviceFilter } from "./device-manager.mjs";
import { findDevices } from "./link-monitor.mjs";
import "./device-manager.css";

export type LinkView = "devices" | "lan" | "setup";
const views = { devices: "Device Manager", lan: "LAN Console", setup: "Pair & settings" } as const;

export function LinkNavigation({ status, view, onChange }: {
  status: LinkStatus;
  view: LinkView;
  onChange: (view: LinkView) => void;
}) {
  const { online, outgoing, incoming, delayed } = linkSummary(status);
  return (
    <>
      <div className="device-switch" role="group" aria-label="Multi-computer sync views">
        {(Object.keys(views) as LinkView[]).map((key) =>
          <button key={key} type="button" aria-pressed={key === view} onClick={() => onChange(key)}>
            {views[key]}
          </button>)}
      </div>
      <div className="device-totals small">
        <span><strong>{online} / {status.peers.length}</strong> online</span>
        <span><strong>{outgoing}</strong> outgoing queued</span>
        <span><strong>{incoming}</strong> incoming pending</span>
      </div>
      {delayed && <p className="link-error small" role="status">
        Incoming sync is delayed. The oldest packet has waited {Math.floor((status.sync_oldest_ms ?? 0) / 1000)} seconds.
      </p>}
    </>
  );
}

export function DeviceManager({ peers, scope, onPair, renderPeer }: {
  scope: string;
  peers: LinkPeer[];
  onPair: () => void;
  renderPeer: (peer: LinkPeer) => ReactNode;
}) {
  const [filter, setFilter] = useState<DeviceFilter>("all");
  const [search, setSearch] = useState("");
  const visible = new Set(findDevices(peers, search, filter));
  return (
    <section className="device-manager" aria-label="Device Manager">
      <div className="row between align-center wrap">
        <strong>Paired Computers ({visible.size} of {peers.length})</strong>
        <button className="btn small" type="button" onClick={onPair}>Pair another computer</button>
      </div>
      {peers.length === 0 ? <p className="muted small">Pair a computer to see its routes, activity and sync health.</p> : (
        <>
          <div className="device-search">
            <input type="search" aria-label="Find a paired computer" placeholder="Name, node ID, address or adapter"
              value={search} onChange={(event) => setSearch(event.target.value)} />
            <select aria-label="Filter computers" value={filter}
              onChange={(event) => setFilter(event.target.value as DeviceFilter)}>
              <option value="all">All computers</option>
              <option value="online">Online</option>
              <option value="offline">Offline</option>
              <option value="queued">With queued packets</option>
            </select>
          </div>
          {visible.size > 1 && (
            <details className="device-jump small">
              <summary>Jump to a computer</summary>
              {Array.from(visible, (peer) => (
                <button key={peer.node_id} type="button" className="btn small ghost"
                  aria-label={`Manage ${peer.name} (${peer.node_id})`}
                  onClick={() => {
                    const card = document.getElementById(scope + "-peer-" + peer.node_id);
                    card?.focus({ preventScroll: true });
                    card?.scrollIntoView({ block: "start" });
                  }}>
                  {peer.name} · {peer.node_id.slice(0, 10)}
                </button>
              ))}
            </details>
          )}
          {!visible.size && <p className="muted small" role="status">
            No matching computers.{" "}
            <button type="button" className="link" onClick={() => { setFilter("all"); setSearch(""); }}>Clear filters</button>
          </p>}
          <div className="link-peers-list">
            {/* Keep route tests and partially entered addresses intact when filtering. */}
            {peers.map((peer) => (
              <div key={peer.node_id} hidden={!visible.has(peer)}>{renderPeer(peer)}</div>
            ))}
          </div>
        </>
      )}
    </section>
  );
}
