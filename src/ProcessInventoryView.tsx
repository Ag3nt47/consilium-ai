import { useEffect, useId, useMemo, useState } from "react";
import { api, type LinkPeer, type ProcessInventory } from "./api";
import { createProcessInventoryReader, processIoRate, processRowsWithRecentCpu, processStatusLabel, processStopStatus, rememberProcessSample, selectProcessRows, type ProcessDisplayRow } from "./process-inventory.mjs";

const columns: { key: keyof ProcessDisplayRow; label: string; direction: "asc" | "desc" }[] = [
  { key: "name", label: "Process", direction: "asc" },
  { key: "pid", label: "PID", direction: "asc" },
  { key: "parent_pid", label: "Parent PID", direction: "asc" },
  { key: "cpu_percent", label: "CPU", direction: "desc" },
  { key: "recent_cpu_percent", label: "CPU avg.", direction: "desc" },
  { key: "memory_bytes", label: "Memory", direction: "desc" },
  { key: "io_read_bytes", label: "Read/s", direction: "desc" },
  { key: "io_write_bytes", label: "Write/s", direction: "desc" },
  { key: "status", label: "Status", direction: "asc" },
  { key: "start_time_secs", label: "Started", direction: "desc" },
];
const readProcessInventory = createProcessInventoryReader((nodeId: string | null) =>
  nodeId === null ? api.processInventory() : api.remoteProcessInventory(nodeId));

function formatBytes(value: number | null, perSecond = false) {
  if (value === null) return "—";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let number = value;
  let unit = 0;
  while (number >= 1024 && unit < units.length - 1) {
    number /= 1024;
    unit++;
  }
  return `${number.toFixed(unit === 0 ? 0 : 1)} ${units[unit]}${perSecond ? "/s" : ""}`;
}

/** Only mounted in the explicitly opened process view, never in the sidebar hover preview. */
export function ProcessInventoryView({ titleId, peers }: { titleId: string; peers: readonly LinkPeer[] }) {
  const [nodeId, setNodeId] = useState<string | null>(null);
  const peer = peers.find((candidate) => candidate.node_id === nodeId);
  const displayName = (candidate: LinkPeer) => peers.filter((item) => item.name === candidate.name).length > 1
    ? `${candidate.name} (${candidate.node_id.slice(0, 10)})` : candidate.name;
  const hostLabel = nodeId === null ? "this computer" : peer ? displayName(peer) : "an unavailable computer";

  return (
    <>
      <h2 id={titleId}>Processes on {hostLabel}</h2>
      {(peers.length > 0 || nodeId !== null) && (
        <label className="process-inventory-host">
          <span>Computer</span>
          <select value={nodeId ?? ""} onChange={(event) => setNodeId(event.target.value || null)}>
            <option value="">This computer</option>
            {nodeId !== null && !peer && <option value={nodeId} disabled>Unavailable computer</option>}
            {peers.map((candidate) => (
              <option key={candidate.node_id} value={candidate.node_id} disabled={!candidate.connected}>
                {displayName(candidate)}{candidate.connected ? "" : " (disconnected)"}
              </option>
            ))}
          </select>
        </label>
      )}
      {nodeId !== null && !peer?.connected ? (
        <p role="status" className="muted small">The selected computer is disconnected or no longer paired. Reconnect it or select another computer.</p>
      ) : (
        <ProcessInventorySample key={nodeId === null ? "local" : `peer:${nodeId}`} nodeId={nodeId} hostLabel={hostLabel} />
      )}
    </>
  );
}

/** Remount on a host change or disconnect so samples and pending results stay with their host. */
function ProcessInventorySample({ nodeId, hostLabel }: { nodeId: string | null; hostLabel: string }) {
  const [samples, setSamples] = useState<ProcessInventory[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [stopping, setStopping] = useState<number | null>(null);
  const [actionStatus, setActionStatus] = useState<string | null>(null);
  const [sort, setSort] = useState<{ key: keyof ProcessDisplayRow; direction: "asc" | "desc" }>({
    key: "cpu_percent", direction: "desc",
  });
  const searchId = useId();

  useEffect(() => {
    let disposed = false;
    let timer: number | undefined;
    async function poll() {
      if (disposed) return;
      let delay = 3000;
      // Requests read the host pressure sampler. Schedule after completion so slow requests cannot overlap.
      if (!document.hidden) {
        try {
          const next = await readProcessInventory(nodeId);
          if (!disposed && !document.hidden) {
            setSamples((previous) => rememberProcessSample(previous, next));
            setError(null);
          }
        } catch (cause) {
          if (!disposed) setError(String(cause));
          // Older or temporarily unreachable peers should not be probed in a tight loop.
          if (nodeId !== null) delay = 15000;
        }
      }
      if (!disposed) timer = window.setTimeout(poll, delay);
    }
    const clearHiddenSamples = () => {
      if (document.hidden) setSamples([]);
    };
    document.addEventListener("visibilitychange", clearHiddenSamples);
    void poll();
    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", clearHiddenSamples);
      window.clearTimeout(timer);
    };
  }, [nodeId]);

  const sample = samples[samples.length - 1];
  const rows = useMemo(() => selectProcessRows(processRowsWithRecentCpu(samples), query, sort.key, sort.direction),
    [samples, query, sort]);

  async function stopProcess(row: ProcessDisplayRow) {
    if (!sample?.supports_stop || row.start_time_secs === null || stopping !== null || error) return;
    setStopping(row.pid);
    setActionStatus(`Waiting for native review of ${row.name} (PID ${row.pid})…`);
    try {
      const result = await api.requestProcessStop(nodeId, { pid: row.pid, name: row.name, start_time_secs: row.start_time_secs });
      setActionStatus(processStopStatus(result));
    } catch (cause) {
      setActionStatus(String(cause));
    } finally {
      setStopping(null);
    }
  }

  return (
    <>
      <p className="muted small process-inventory-explanation">
        CPU is the share of the whole computer. Memory is resident RAM. Each rate uses the full interval between measurable counter changes.
        {" "}{sample?.io_scope === "all_io" ? "Windows reports all process I/O." : sample ? "This host reports disk I/O." : ""}
        {" "}CPU avg. uses three observed intervals for the same process.
        {" "}A dash means no comparable measurement is available, including unchanged counters with unconfirmed freshness.
      </p>
      <div className="process-inventory-toolbar">
        <label htmlFor={searchId} className="process-inventory-search">
          <span>Search processes</span>
          <input id={searchId} type="search" value={query} onChange={(event) => setQuery(event.target.value)}
            placeholder="Name, PID or status" autoFocus />
        </label>
        {sample && (
          <div className="process-inventory-summary muted small">
            <span>{rows.length} of {sample.processes.length} processes</span>
            <span>
              Sampled {new Date(sample.sampled_at_ms).toLocaleTimeString()}
              {sample.interval_ms !== null ? ` · ${(sample.interval_ms / 1000).toFixed(1)}s interval` : " · interval pending"}
            </span>
          </div>
        )}
      </div>
      {error && <p role="status" className="muted small">
        {sample ? "Refresh unavailable. Showing the last sample." : "Waiting for a process sample."} {error}
      </p>}
      {sample && <p className="muted small">
        {sample.supports_stop
          ? "Stop opens native review of a fresh process instance. A paired host must confirm its own actions."
          : "Exact-instance Stop is unavailable on this computer."}
        {" "}Allow, Block and Undo are unavailable in this version.
      </p>}
      {actionStatus && <p role="status" className="muted small">{actionStatus}</p>}
      {!sample && !error && <p role="status" className="muted small">Reading the process sample from {hostLabel}…</p>}
      {sample && (
        <div className="process-inventory-scroll" tabIndex={0} role="region" aria-label={`Processes on ${hostLabel}`}>
          <table className="process-inventory-table" aria-label={`Process inventory on ${hostLabel}`}>
            <thead>
              <tr>
                {columns.map((column) => (
                  <th key={column.key} scope="col"
                    aria-sort={sort.key === column.key ? (sort.direction === "asc" ? "ascending" : "descending") : undefined}>
                    <button type="button" onClick={() => setSort((previous) => ({
                      key: column.key,
                      direction: previous.key === column.key
                        ? (previous.direction === "asc" ? "desc" : "asc") : column.direction,
                    }))}>
                      {column.label}
                      {sort.key === column.key && <span aria-hidden="true"> {sort.direction === "asc" ? "↑" : "↓"}</span>}
                    </button>
                  </th>
                ))}
                {sample.supports_stop && <th scope="col">Action</th>}
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr key={`${row.pid}:${row.start_time_secs ?? "unknown"}`}>
                  <th scope="row" className="process-inventory-name">{row.name || "Unknown"}</th>
                  <td>{row.pid}</td>
                  <td>{row.parent_pid ?? "—"}</td>
                  <td>{row.cpu_percent === null ? "—" : `${row.cpu_percent.toFixed(2)}%`}</td>
                  <td>{row.recent_cpu_percent === null ? "—" : `${row.recent_cpu_percent.toFixed(2)}%`}</td>
                  <td>{formatBytes(row.memory_bytes)}</td>
                  <td>{formatBytes(processIoRate(row.io_read_bytes, row.io_interval_ms), true)}</td>
                  <td>{formatBytes(processIoRate(row.io_write_bytes, row.io_interval_ms), true)}</td>
                  <td title={row.status?.toLowerCase() === "zombie" ? "The OS reports a terminated process awaiting its parent." : undefined}>
                    {processStatusLabel(row.status)}
                  </td>
                  <td>{row.start_time_secs === null ? "—" : new Date(row.start_time_secs * 1000).toLocaleString()}</td>
                  {sample.supports_stop && <td>
                    {row.start_time_secs === null ? <span title="This process has no reported start identity">—</span> : (
                      <button type="button" className="btn small danger-hover"
                        disabled={stopping !== null || Boolean(error)} onClick={() => void stopProcess(row)}
                        aria-label={`Review stop for ${row.name} (PID ${row.pid}) on ${hostLabel}`}>
                        {stopping === row.pid ? "Reviewing…" : "Stop…"}
                      </button>
                    )}
                  </td>}
                </tr>
              ))}
              {!rows.length && <tr><td colSpan={columns.length + (sample.supports_stop ? 1 : 0)} className="muted small">
                {sample.processes.length ? "No processes match your search." : "No inspectable processes in this sample."}
              </td></tr>}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
