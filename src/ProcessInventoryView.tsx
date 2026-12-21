import { useEffect, useId, useMemo, useState } from "react";
import { api, type LinkPeer, type PolicyAction, type PolicySubject, type ProcessInventory } from "./api";
import { createProcessInventoryReader, processIoRate, processPolicyStatus, processRowsWithRecentCpu, processStatusLabel, processStopStatus, rememberProcessSample, selectProcessRows, type ProcessDisplayRow } from "./process-inventory.mjs";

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
  const [reviewingPolicy, setReviewingPolicy] = useState(false);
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
  const rules = sample?.policy_rules ?? [];
  const actionBusy = stopping !== null || reviewingPolicy || Boolean(error);
  const hasProcessActions = !!(sample?.supports_stop || sample?.supports_policy);
  const rows = useMemo(() => selectProcessRows(processRowsWithRecentCpu(samples), query, sort.key, sort.direction),
    [samples, query, sort]);

  async function stopProcess(row: ProcessDisplayRow) {
    if (!sample?.supports_stop || row.start_time_secs === null || actionBusy) return;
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

  async function changePolicy(action: PolicyAction, subject: PolicySubject) {
    if (!sample || actionBusy || (action === "block" && !sample.supports_policy)) return;
    setReviewingPolicy(true);
    setActionStatus("Waiting for native executable policy review…");
    try {
      setActionStatus(processPolicyStatus(await api.requestProcessPolicy(nodeId, action, subject)));
    } catch (cause) {
      setActionStatus(String(cause));
    } finally {
      setReviewingPolicy(false);
    }
  }

  function policyForRow(action: PolicyAction, row: ProcessDisplayRow) {
    if (row.start_time_secs === null) return;
    void changePolicy(action, { kind: "process", target: { pid: row.pid, name: row.name, start_time_secs: row.start_time_secs } });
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
        {" "}{sample.supports_policy
          ? "Allow and Block manage the verified executable version on its owning computer. Block checks matching same-account instances while Consilium is open; Undo changes the rule."
          : "Executable policy enforcement is unavailable on this computer."}
      </p>}
      {actionStatus && <p role="status" className="muted small">{actionStatus}</p>}
      {!!rules.length && (
        <section className="process-policy-list" aria-label={`Executable policies on ${hostLabel}`}>
          <h3>Executable policies</h3>
          {rules.map((rule) => {
            const subject: PolicySubject = { kind: "rule", key: rule.executable.key, revision: rule.revision };
            return (
              <div className="process-policy-rule" key={rule.executable.key}>
                <div className="process-policy-label">
                  <strong>{rule.executable.name}</strong>
                  <span className="muted small">{rule.decision === "block" ? "Block rule" : "Allow rule"} · {rule.executable.key.slice(0, 12)}</span>
                  {rule.last_enforcement && <span className="muted small">{rule.last_enforcement}</span>}
                  {rule.decision === "block" && !rule.last_enforcement && sample?.supports_policy && <span className="muted small">Monitoring matching running instances…</span>}
                </div>
                <div className="row">
                  <button type="button" className="btn small" disabled={actionBusy || rule.decision === "allow"} onClick={() => void changePolicy("allow", subject)} aria-label={`Allow ${rule.executable.name} (${rule.executable.key.slice(0, 12)})`}>Allow…</button>
                  <button type="button" className="btn small danger-hover" disabled={actionBusy || !sample?.supports_policy || rule.decision === "block"} onClick={() => void changePolicy("block", subject)} aria-label={`Block ${rule.executable.name} (${rule.executable.key.slice(0, 12)})`}>Block…</button>
                  <button type="button" className="btn small" disabled={actionBusy} onClick={() => void changePolicy("undo", subject)} aria-label={`Undo policy for ${rule.executable.name} (${rule.executable.key.slice(0, 12)})`}>Undo…</button>
                </div>
              </div>
            );
          })}
        </section>
      )}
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
                {hasProcessActions && <th scope="col">Actions</th>}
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
                  {hasProcessActions && <td>
                    {row.start_time_secs === null || !row.name ? <span title="This process has no reported start identity">—</span> : <div className="process-row-actions">
                      {sample.supports_stop && <button type="button" className="btn small danger-hover"
                        disabled={actionBusy} onClick={() => void stopProcess(row)}
                        aria-label={`Review stop for ${row.name} (PID ${row.pid}) on ${hostLabel}`}>
                        {stopping === row.pid ? "Reviewing…" : "Stop…"}
                      </button>}
                      {sample.supports_policy && <>
                        <button type="button" className="btn small" disabled={actionBusy} onClick={() => policyForRow("allow", row)} aria-label={`Review allow for ${row.name} (PID ${row.pid}) on ${hostLabel}`}>Allow…</button>
                        <button type="button" className="btn small danger-hover" disabled={actionBusy} onClick={() => policyForRow("block", row)} aria-label={`Review block for ${row.name} (PID ${row.pid}) on ${hostLabel}`}>Block…</button>
                      </>}
                    </div>}
                  </td>}
                </tr>
              ))}
              {!rows.length && <tr><td colSpan={columns.length + (hasProcessActions ? 1 : 0)} className="muted small">
                {sample.processes.length ? "No processes match your search." : "No inspectable processes in this sample."}
              </td></tr>}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
