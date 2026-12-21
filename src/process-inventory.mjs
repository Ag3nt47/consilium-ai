/** Convert an observed I/O byte delta to bytes per second using its actual sample interval. */
export function processIoRate(bytes, intervalMs) {
  if (!Number.isFinite(bytes) || bytes < 0 || !Number.isFinite(intervalMs) || intervalMs <= 0) return null;
  return bytes * 1000 / intervalMs;
}

export function processStatusLabel(status) {
  if (status === null) return "—";
  return status.toLowerCase() === "zombie" ? "Defunct (Zombie)" : status;
}

export function processStopStatus(result) {
  if (result.state === "declined") return "Process stop cancelled.";
  if (result.state === "failed") return result.detail;
  if (result.state === "stop_result" && result.outcome === "stopped") return `Process exit confirmed. Receipt ${result.receipt_id}.`;
  if (result.state === "stop_result" && result.outcome === "stop_requested") return `Stop requested. Process exit has not been confirmed. Receipt ${result.receipt_id}.`;
  return "No confirmed process-action result. Refresh the inventory.";
}

export function processPolicyStatus(result) {
  if (result.state === "declined") return "Executable policy change cancelled.";
  if (result.state === "failed") return result.detail;
  if (result.state === "policy_result") {
    const detail = result.rule?.decision === "block" ? "Block rule saved. Consilium will monitor matching running instances when enforcement is available."
      : result.rule?.decision === "allow" ? "Allow rule saved. Consilium permits matching instances."
      : "Previous policy removed.";
    return `${detail} Receipt ${result.receipt_id}.`;
  }
  return "No confirmed policy result. Refresh the executable policy.";
}

/** Share a pending read for the same host across a quick close/reopen or React's remount. */
export function createProcessInventoryReader(read) {
  const pending = new Map();
  return (host) => {
    if (pending.has(host)) return pending.get(host);
    const request = read(host).finally(() => { pending.delete(host); });
    pending.set(host, request);
    return request;
  };
}

/** Hold only three distinct observations from this open process view. */
export function rememberProcessSample(previous, sample) {
  const last = previous[previous.length - 1];
  if (last?.generation === sample.generation) {
    if (last.sampled_at_ms !== sample.sampled_at_ms) return [sample];
    // Policy revisions and last enforcement results can change between two reads of the
    // same pressure sample. Replace that observation without counting another CPU interval.
    if (last.supports_stop !== sample.supports_stop || last.supports_policy !== sample.supports_policy
        || JSON.stringify(last.policy_rules ?? []) !== JSON.stringify(sample.policy_rules ?? [])) {
      return [...previous.slice(0, -1), sample];
    }
    return previous;
  }
  if (last && sample.generation < last.generation) return [sample];
  return [...previous.slice(-2), sample];
}

function processIdentity(row) {
  return row.start_time_secs === null ? null : `${row.pid}:${row.start_time_secs}`;
}

/** Weight CPU averages by the observed intervals; never carry data across PID reuse. */
export function processRowsWithRecentCpu(samples) {
  const latest = samples[samples.length - 1];
  if (!latest) return [];
  const recent = samples.slice(-3);
  const validIntervals = recent.length === 3
    && new Set(recent.map((sample) => sample.generation)).size === 3;
  const byIdentity = validIntervals
    ? recent.map((sample) => new Map(sample.processes.filter((row) => processIdentity(row) !== null)
      .map((row) => [processIdentity(row), row])))
    : [];
  return latest.processes.map((row) => {
    const id = processIdentity(row);
    let recent_cpu_percent = null;
    if (id !== null && validIntervals) {
      const values = byIdentity.map((processes) => processes.get(id));
      if (values.every((value) => Number.isFinite(value?.cpu_percent)
          && Number.isFinite(value.cpu_interval_ms) && value.cpu_interval_ms > 0)) {
        const total = values.reduce((sum, value) => sum + value.cpu_interval_ms, 0);
        recent_cpu_percent = values.reduce((sum, value) => sum + value.cpu_percent * value.cpu_interval_ms, 0) / total;
      }
    }
    return { ...row, recent_cpu_percent };
  });
}

function sortValue(row, key) {
  if (key === "status" && row.status !== null) return processStatusLabel(row.status);
  if (key === "io_read_bytes") return processIoRate(row.io_read_bytes, row.io_interval_ms);
  if (key === "io_write_bytes") return processIoRate(row.io_write_bytes, row.io_interval_ms);
  return row[key];
}

/** Filter without dropping unmeasured processes, and sort unavailable values last in either direction. */
export function selectProcessRows(rows, query, key, direction) {
  const search = query.trim().toLowerCase();
  return rows.filter((row) => {
    if (!search) return true;
    return [row.name || "Unknown", String(row.pid), row.parent_pid === null ? "" : String(row.parent_pid), processStatusLabel(row.status)]
      .some((value) => value.toLowerCase().includes(search));
  }).sort((left, right) => {
    const a = sortValue(left, key);
    const b = sortValue(right, key);
    if (a === null && b !== null) return 1;
    if (a !== null && b === null) return -1;
    const order = typeof a === "string" && typeof b === "string" ? a.localeCompare(b, undefined, { sensitivity: "base" })
      : typeof a === "number" && typeof b === "number" ? a - b : 0;
    if (order) return direction === "asc" ? order : -order;
    return left.pid - right.pid;
  });
}
