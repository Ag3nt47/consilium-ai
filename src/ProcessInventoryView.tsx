import { useEffect, useId, useMemo, useState } from "react";
import { api, type ProcessInventory } from "./api";
import { createProcessInventoryReader, processIoRate, processRowsWithRecentCpu, processStatusLabel, rememberProcessSample, selectProcessRows, type ProcessDisplayRow } from "./process-inventory.mjs";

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
const readProcessInventory = createProcessInventoryReader(() => api.processInventory());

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
export function ProcessInventoryView({ titleId }: { titleId: string }) {
  const [samples, setSamples] = useState<ProcessInventory[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<{ key: keyof ProcessDisplayRow; direction: "asc" | "desc" }>({
    key: "cpu_percent", direction: "desc",
  });
  const searchId = useId();

  useEffect(() => {
    let disposed = false;
    let timer: number | undefined;
    async function poll() {
      if (disposed) return;
      // This only reads the cache maintained by the existing host pressure sampler.
      // Schedule after completion so slow requests cannot overlap.
      if (!document.hidden) {
        try {
          const next = await readProcessInventory();
          if (!disposed && !document.hidden) {
            setSamples((previous) => rememberProcessSample(previous, next));
            setError(null);
          }
        } catch (cause) {
          if (!disposed) setError(String(cause));
        }
      }
      if (!disposed) timer = window.setTimeout(poll, 3000);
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
  }, []);

  const sample = samples[samples.length - 1];
  const rows = useMemo(() => selectProcessRows(processRowsWithRecentCpu(samples), query, sort.key, sort.direction),
    [samples, query, sort]);

  return (
    <>
      <h2 id={titleId}>Processes on this computer</h2>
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
      {!sample && !error && <p role="status" className="muted small">Reading the local process sample…</p>}
      {sample && (
        <div className="process-inventory-scroll" tabIndex={0} role="region" aria-label="Local processes">
          <table className="process-inventory-table" aria-label="Local process inventory">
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
                  <td>{formatBytes(processIoRate(row.io_read_bytes, row.io_read_interval_ms), true)}</td>
                  <td>{formatBytes(processIoRate(row.io_write_bytes, row.io_write_interval_ms), true)}</td>
                  <td title={row.status?.toLowerCase() === "zombie" ? "The OS reports a terminated process awaiting its parent." : undefined}>
                    {processStatusLabel(row.status)}
                  </td>
                  <td>{row.start_time_secs === null ? "—" : new Date(row.start_time_secs * 1000).toLocaleString()}</td>
                </tr>
              ))}
              {!rows.length && <tr><td colSpan={columns.length} className="muted small">
                {sample.processes.length ? "No processes match your search." : "No inspectable processes in this sample."}
              </td></tr>}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
