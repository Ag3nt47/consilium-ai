function formatSpace(bytes) {
  if (bytes == null) return "unavailable";
  const unit = bytes >= 2 ** 30 ? 3 : bytes >= 2 ** 20 ? 2 : bytes >= 1024 ? 1 : 0;
  const amount = (bytes / 1024 ** unit).toLocaleString(undefined, { maximumFractionDigits: 2 });
  return amount + " " + ["B", "KiB", "MiB", "GiB"][unit];
}

// The cleaner may finish between checks. Its final record retains the opening
// measurement so both notices can still be delivered while the app is open.
export function cleanupNotices(status, seen, openedAt, now) {
  if (!status) return [];
  const { state, runId, drive, startedAt, finishedAt, freeBefore, freeAfter, reclaimedBytes } = status;
  const running = state === "running";
  const timestamp = running ? startedAt : finishedAt;
  if (timestamp == null || timestamp > now + 60_000 || now - timestamp > (running ? 2 : 24) * 3600_000) return [];
  const id = runId + "/" + state;
  const startId = runId + "/running";
  if (id === seen || (running && seen?.startsWith(runId + "/"))) return [];
  const space = drive ? "Free on " + drive : "Free space";
  const notices = [];
  if (running || (startedAt >= openedAt && seen !== startId)) {
    const title = status.reason === "low-disk" ? "Low disk space · Cleanup started"
      : status.reason === "post-update" ? "Post-update cleanup started" : "Cleanup started";
    notices.push({ id: startId, state: "running", title, detail: space + " · " + formatSpace(freeBefore) });
  }
  if (!running) {
    const title = state === "failed" ? "Cleanup ended with errors" : "Cleanup finished";
    const removed = reclaimedBytes == null ? "" : " · " + formatSpace(reclaimedBytes) + " removed";
    const detail = space + " · " + formatSpace(freeBefore) + " before → " + formatSpace(freeAfter) + " after" + removed;
    notices.push({ id, state, title, detail });
  }
  return notices;
}
