export const PLAYBACK_BAND_COUNT = 24;
export const SILENT_PLAYBACK_BANDS = Object.freeze(new Array(PLAYBACK_BAND_COUNT).fill(0));

function normalized(value) {
  return Math.max(0, Math.min(1, value));
}

function snapshot(event) {
  if (!event || typeof event.leaseId !== "string" || !event.leaseId) return null;
  if (event.state === "stopped" || event.state === "error") {
    return { state: "unavailable", bands: SILENT_PLAYBACK_BANDS, peak: 0 };
  }
  if (event.state !== "running" || !Array.isArray(event.bands) ||
      event.bands.length !== PLAYBACK_BAND_COUNT || !event.bands.every(Number.isFinite) ||
      !Number.isFinite(event.peak)) return null;
  return { state: "running", bands: event.bands.map(normalized), peak: normalized(event.peak) };
}

/** Listen before starting playback capture. Early frames are matched to the returned lease. */
export function watchPlaybackSpectrum({ listen, start, stop }, onSnapshot) {
  let closed = false;
  let release;
  let leaseId;
  const pending = new Map();

  async function stopLease(id) {
    try { await stop(id); } catch { /* native shutdown can win the race */ }
  }

  function close() {
    if (closed) return;
    closed = true;
    pending.clear();
    release?.();
    if (leaseId) void stopLease(leaseId);
  }

  function publish(next) {
    onSnapshot(next);
    if (next.state === "unavailable") close();
  }

  function receive(event) {
    if (closed || (leaseId && event?.leaseId !== leaseId)) return;
    const next = snapshot(event);
    if (!next) return;
    if (leaseId) {
      publish(next);
    } else if (pending.get(event.leaseId)?.state !== "unavailable") {
      pending.set(event.leaseId, next);
      if (pending.size > 8) pending.delete(pending.keys().next().value);
    }
  }

  async function open() {
    try {
      const unsubscribe = await listen(receive);
      if (closed) {
        unsubscribe();
        return;
      }
      release = unsubscribe;
      const lease = await start();
      if (!lease || typeof lease.leaseId !== "string" || !lease.leaseId) {
        throw new Error("Invalid audio capture lease");
      }
      if (closed) {
        await stopLease(lease.leaseId);
        return;
      }
      leaseId = lease.leaseId;
      if (lease.bandCount !== PLAYBACK_BAND_COUNT || lease.sampleRate !== 44100 ||
          lease.source !== "app-process-tree") {
        throw new Error("Unsupported playback capture");
      }
      const early = pending.get(leaseId);
      pending.clear();
      if (early) publish(early);
    } catch {
      if (!closed) publish({ state: "unavailable", bands: SILENT_PLAYBACK_BANDS, peak: 0 });
    }
  }

  onSnapshot({ state: "waiting", bands: SILENT_PLAYBACK_BANDS, peak: 0 });
  void open();
  return close;
}
