import { useEffect, useRef, useState } from "react";
import type { LinkPeer, LinkStatus } from "./api";
import { LanNotes } from "./LanNotes";
import { deviceRoute, findDevices, linkHistory, syncDelayed, type LinkChange } from "./link-monitor.mjs";
import "./link-monitor.css";

function goTo(id: string) {
  const section = document.getElementById(id);
  section?.focus({ preventScroll: true });
  section?.scrollIntoView({ block: "start" });
}

export function DeviceManager({ peers, scope }: { peers: LinkPeer[]; scope: string }) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("all");
  const results = findDevices(peers, query, filter);
  const online = peers.filter((peer) => peer.connected).length;
  return (
    <details className="link-monitor small">
      <summary>Device manager <span className="muted">· {online} of {peers.length} connected</span></summary>
      <div className="row wrap gap-sm">
        <input type="search" placeholder="Name, ID, address or adapter" aria-label="Search paired computers"
          value={query} onChange={(event) => setQuery(event.target.value)} />
        <select aria-label="Filter paired computers" value={filter} onChange={(event) => setFilter(event.target.value)}>
          <option value="all">All paired</option>
          <option value="connected">Connected</option>
          <option value="offline">Offline</option>
          <option value="queued">Outbox waiting</option>
        </select>
        <button type="button" className="btn small" onClick={() => goTo(scope + "-pair")}>Pair a computer</button>
      </div>
      {!results.length && <p className="muted">{peers.length ? "No matching computers." : "No computers paired yet."}</p>}
      {results.map((peer) => (
        <div key={peer.node_id} className="link-device">
          <div>
            <strong>{peer.name}</strong> · <code>{peer.node_id.slice(0, 10)}</code>
            <div>{peer.connected ? "Connected" : "Offline"} · {peer.queued} queued
              {peer.connected && peer.rtt_ms != null && " · " + peer.rtt_ms + " ms"}
            </div>
            <div className="muted">{peer.connected ? deviceRoute(peer) : peer.last_seen_ms
              ? "Last seen " + new Date(peer.last_seen_ms).toLocaleString() : "Last seen unknown"}</div>
          </div>
          <button type="button" className="btn small ghost" onClick={() => goTo(scope + "-peer-" + peer.node_id)}
            aria-label={`Manage ${peer.name} (${peer.node_id})`}>Manage</button>
        </div>
      ))}
    </details>
  );
}

export function LanConsole({ status }: { status: LinkStatus }) {
  const previous = useRef(status);
  const [history, setHistory] = useState<LinkChange[]>([]);
  const [node, setNode] = useState("");
  useEffect(() => {
    const before = previous.current;
    previous.current = status;
    const time = Date.now();
    setHistory((current) => linkHistory(current, before, status, time));
  }, [status]);

  // Keep removed peers selectable while their entries are in the log.
  const devices = new Map(status.peers.map((peer) => [peer.node_id, peer.name]));
  for (const entry of history) {
    if (entry.node && !devices.has(entry.node)) devices.set(entry.node, entry.name ?? entry.node);
  }
  const visible = node ? history.filter((entry) => entry.node === node) : history;
  const waiting = status.peers.reduce((sum, peer) => sum + peer.queued, 0);
  const incoming = status.sync_pending ?? 0;
  const delayed = syncDelayed(status);
  return (
    <details className="link-monitor small">
      <summary>LAN console <span className={delayed ? "link-delayed" : "muted"}>
        · {waiting} outgoing · {incoming} incoming{delayed && " delayed"}
      </span></summary>
      <div className="muted">
        {waiting} awaiting acknowledgement. {incoming} waiting for local chat processing.
        {incoming > 0 && status.sync_oldest_ms != null && ` Oldest packet waited ${Math.floor(status.sync_oldest_ms / 1000)} s.`}
      </div>
      {status.peers.filter((peer) => !!peer.rejected).map((peer) => (
        <p key={peer.node_id} className="link-delayed">{peer.name} · {peer.rejected} rejected packets</p>
      ))}
      <LanNotes peers={status.peers} />
      <div className="row wrap gap-sm">
        <strong>Recent changes</strong>
        <select aria-label="Filter LAN history" value={node} onChange={(event) => setNode(event.target.value)}>
          <option value="">All changes</option>
          {node && !devices.has(node) && <option value={node} disabled>Previous device unavailable</option>}
          {Array.from(devices, ([id, name]) => <option key={id} value={id}>{name} · {id.slice(0, 10)}</option>)}
        </select>
        <button type="button" className="btn small ghost" disabled={!history.length}
          onClick={() => { setHistory([]); setNode(""); }}>Clear all changes</button>
      </div>
      <p className="muted">Up to 100 changes seen in this panel. Checked every five seconds. Newest first.</p>
      {!visible.length ? <p>No changes observed.</p> : (
        <ol className="link-history" aria-label="LAN changes">
          {visible.map((entry, index) => (
            <li key={index}>
              <time title={new Date(entry.time).toLocaleString()}>{new Date(entry.time).toLocaleTimeString()}</time>
              <span>{entry.node ? `${entry.name} · ${entry.node.slice(0, 10)}` : "This computer"} · {entry.message}</span>
            </li>
          ))}
        </ol>
      )}
    </details>
  );
}
