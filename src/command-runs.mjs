export function manualKeys(runs, conversation) {
  return new Set(runs.filter((run) => run.conversation === conversation)
    .map((run) => run.key));
}

export async function runTracked(update, conversation, key, submit) {
  const token = { conversation, key };
  update((runs) => [...runs, token]);
  try {
    return await submit();
  } finally {
    update((runs) => runs.filter((run) => run !== token));
  }
}

export function pollCommandKeys(conversation, read, accept, interval, clock = window) {
  let live = true;
  let issued = 0;
  let applied = 0;
  const poll = async () => {
    const ticket = ++issued;
    let keys;
    try {
      keys = await read(conversation);
    } catch {
      return;
    }
    if (!live || ticket <= applied) return;
    applied = ticket;
    accept(keys);
  };
  void poll();
  const timer = clock.setInterval(poll, interval);
  return () => {
    live = false;
    clock.clearInterval(timer);
  };
}

/** Own running and receipt-pending progress for one conversation. */
export function followCommandProgress(conversation, {
  subscribe, post, tryFinish, remove,
}) {
  // null means running. A timestamp means waiting for a receipt.
  const tracked = new Map();
  const progressId = (key) => "command:" + conversation + ":" + key;
  let first = true;
  let stopped = false;

  const stopPolling = subscribe((keys) => {
    if (stopped) return;
    const current = new Set(keys);
    for (const key of current) {
      const isNew = !tracked.has(key);
      tracked.set(key, null);
      if (isNew) post(progressId(key), key, first);
    }
    first = false;

    const now = Date.now();
    for (const [key, endedAt] of tracked) {
      if (current.has(key)) continue;
      const since = endedAt ?? now;
      if (tryFinish(progressId(key), key, now - since)) {
        tracked.delete(key);
      } else {
        tracked.set(key, since);
      }
    }
  });

  return () => {
    if (stopped) return;
    stopped = true;
    stopPolling();
    for (const key of tracked.keys()) remove(progressId(key));
    tracked.clear();
  };
}
