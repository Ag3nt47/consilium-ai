/** Convert an observed I/O byte delta to bytes per second using its actual sample interval. */
export function processIoRate(bytes, intervalMs) {
  if (!Number.isFinite(bytes) || bytes < 0 || !Number.isFinite(intervalMs) || intervalMs <= 0) return null;
  return bytes * 1000 / intervalMs;
}

export function processStatusLabel(status) {
  if (status === null) return "—";
  return status.toLowerCase() === "zombie" ? "Defunct (Zombie)" : status;
}

/** Share a pending cached read across a quick close/reopen or React's development remount. */
export function createProcessInventoryReader(read) {
  let pending = null;
  return () => {
    if (pending) return pending;
    pending = read().finally(() => { pending = null; });
    return pending;
  };
}

/** Hold only three distinct observations from this open process view. */
export function rememberProcessSample(previous, sample) {
  const last = previous[previous.length - 1];
  if (last?.generation === sample.generation) return previous;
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
    && new Set(recent.map((sample) => sample.generation)).size === 3
    && recent.every((sample) => Number.isFinite(sample.interval_ms) && sample.interval_ms > 0);
  const byIdentity = validIntervals
    ? recent.map((sample) => new Map(sample.processes.filter((row) => processIdentity(row) !== null)
      .map((row) => [processIdentity(row), row.cpu_percent])))
    : [];
  return latest.processes.map((row) => {
    const id = processIdentity(row);
    let recent_cpu_percent = null;
    if (id !== null && validIntervals) {
      const values = byIdentity.map((cpu) => cpu.get(id));
      if (values.every((value) => Number.isFinite(value))) {
        const total = recent.reduce((sum, sample) => sum + sample.interval_ms, 0);
        recent_cpu_percent = values.reduce((sum, value, index) => sum + value * recent[index].interval_ms, 0) / total;
      }
    }
    return { ...row, recent_cpu_percent };
  });
}

/** Filter without dropping unmeasured processes, and sort unavailable values last in either direction. */
export function selectProcessRows(rows, query, key, direction) {
  const search = query.trim().toLowerCase();
  return rows.filter((row) => {
    if (!search) return true;
    return [row.name || "Unknown", String(row.pid), row.parent_pid === null ? "" : String(row.parent_pid), processStatusLabel(row.status)]
      .some((value) => value.toLowerCase().includes(search));
  }).sort((left, right) => {
    const a = key === "status" && left.status !== null ? processStatusLabel(left.status) : left[key];
    const b = key === "status" && right.status !== null ? processStatusLabel(right.status) : right[key];
    if (a === null && b !== null) return 1;
    if (a !== null && b === null) return -1;
    const order = typeof a === "string" && typeof b === "string" ? a.localeCompare(b, undefined, { sensitivity: "base" })
      : typeof a === "number" && typeof b === "number" ? a - b : 0;
    if (order) return direction === "asc" ? order : -order;
    return left.pid - right.pid;
  });
}
