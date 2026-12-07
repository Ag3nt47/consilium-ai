/** A shared chat earns a green check only after verified connection and reconciliation. */
export function conversationSyncBadge(status, verified = true) {
  if (status?.shared !== true) return null;
  if (!verified || status.verified === false) return {
    state: "unavailable", mark: "✕", label: "Shared chat: sync status unavailable",
    reason: "The connection and latest changes could not be verified. Checking again automatically.",
  };
  if (status.connected !== true) return {
    state: "disconnected", mark: "✕", label: "Shared chat: disconnected",
    reason: "Changes will be reconciled when the linked computer reconnects.",
  };
  if (status.synced !== true) return {
    state: "syncing", mark: "✕", label: "Shared chat: out of sync",
    reason: "Connected, but the linked computers have not confirmed the same messages, files and title yet.",
  };
  return {
    state: "synced", mark: "✓", label: "Shared chat: connected and in sync",
    reason: "The linked computers have confirmed the same messages, files and title.",
  };
}

/** Coalesces refreshes, rejects snapshots overtaken by a sync change, and expires a stalled read. */
export function createConversationSyncReader(read, report, options = {}) {
  const setTimer = options.setTimer ?? setTimeout;
  const clearTimer = options.clearTimer ?? clearTimeout;
  const timeoutMs = options.timeoutMs ?? 10_000;
  let snapshot = {};
  let epoch = 0;
  let stopped = false;
  let reading = false;
  let queued = false;
  let timer;
  let cancelRead;
  const expired = Symbol("expired");
  const cancelled = Symbol("cancelled");
  const unavailable = () => { if (!stopped) report({ statuses: snapshot, verified: false }); };

  async function refresh() {
    if (stopped) return;
    queued = true;
    if (reading) return;
    reading = true;
    try {
      do {
        queued = false;
        const issued = epoch;
        const boundary = new Promise((_, reject) => {
          cancelRead = reject;
          timer = setTimer(() => reject(expired), timeoutMs);
        });
        try {
          const received = await Promise.race([read(), boundary]);
          if (!stopped && issued === epoch) {
            let statuses = received;
            // Absence is not evidence that a formerly shared chat became local. Preserve its
            // identity with a red, unverified status until the server reports it explicitly.
            for (const [id, previous] of Object.entries(snapshot)) {
              const current = received[id];
              if (previous.shared === true && current?.shared !== true && current?.shared !== false) {
                if (statuses === received) statuses = { ...received };
                statuses[id] = { ...previous, verified: false };
              }
            }
            snapshot = statuses;
            report({ statuses, verified: true });
          }
        } catch (error) {
          // A lost IPC response must not block every later reconnect or poll. Wait for the next
          // poll after a timeout, rather than starting an endless retry loop inside this call.
          if (error === expired) queued = false;
          unavailable();
        } finally {
          clearTimer(timer);
          cancelRead = undefined;
        }
      } while (queued && !stopped);
    } finally {
      reading = false;
    }
  }

  return {
    refresh,
    invalidate() { epoch++; unavailable(); return refresh(); },
    stop() { stopped = true; clearTimer(timer); cancelRead?.(cancelled); },
  };
}
