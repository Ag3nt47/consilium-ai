import { useEffect, useRef, useState } from "react";
import type { LinkStatus } from "./api";
import { linkHistory, type LinkChange } from "./link-monitor.mjs";
import "./link-monitor.css";

export function LanActivity({ status }: { status: LinkStatus }) {
  const previous = useRef(status);
  const [history, setHistory] = useState<LinkChange[]>([]);
  const [node, setNode] = useState("");
  useEffect(() => {
    const before = previous.current;
    previous.current = status;
    const time = Date.now();
    if (before.node_id !== status.node_id) setNode("");
    setHistory((current) => linkHistory(current, before, status, time));
  }, [status]);

  // Keep removed peers selectable while their entries are in the log.
  const devices = new Map(status.peers.map((peer) => [peer.node_id, peer.name]));
  for (const entry of history) {
    if (entry.node && !devices.has(entry.node)) devices.set(entry.node, entry.name ?? entry.node);
  }
  const visible = node ? history.filter((entry) => entry.node === node) : history;
  const incoming = status.sync_pending ?? 0;
  return (
    <section className="link-monitor small" aria-label="LAN activity">
      <div className="muted">
        Outgoing packets await acknowledgement. Incoming packets await local chat processing.
        {incoming > 0 && status.sync_oldest_ms != null && ` Oldest packet waited ${Math.floor(status.sync_oldest_ms / 1000)} s.`}
      </div>
      {status.peers.filter((peer) => !!peer.rejected).map((peer) => (
        <p key={peer.node_id} className="link-delayed">{peer.name} · {peer.rejected} rejected packets</p>
      ))}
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
      <p className="muted">The latest 100 changes appear newest first. Checks run every five seconds and may miss brief outages.
        Reconnection times measure the gap between the first offline check and the next online check.</p>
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
    </section>
  );
}
