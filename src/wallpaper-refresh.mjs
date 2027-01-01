const MINUTE = 60_000;
const NORMAL = 30 * MINUTE;

// Today's offline cache is useful on startup. A failed refresh must not replace
// the displayed picture or erase its title and attribution.
export function keepWallpaper(current, next) {
  return next && (!next.fallback || !current) ? next : current;
}

/** One watcher per archive selection. Use local dates, including on short or long DST days. */
export function watchWallpaper(load, show, win = window, doc = document, now = Date.now) {
  let stopped = false;
  let pending = false;
  let reconnected = false;
  let timer;
  let day;
  let checked;
  let retry = 0;

  async function check(event) {
    if (stopped) return;
    // On wake the network can return before visibility or before a stale load fails.
    if (event?.type === "online") reconnected = true;
    if (pending) return;
    win.clearTimeout(timer);
    if (doc.visibilityState !== "visible") return;

    let reconnectRetry = false;
    const started = now();
    const today = new Date(started).toDateString();
    if (day !== today || started < checked) retry = 0;
    else {
      const remaining = (retry || NORMAL) - (started - checked);
      reconnectRetry = remaining > 0 && retry > 0 && reconnected;
      if (remaining > 0 && !reconnectRetry) {
        // Recheck the wall clock after sleep even if the window never lost focus.
        const midnight = new Date(started).setHours(24, 0, 0, 0);
        timer = win.setTimeout(check, Math.min(MINUTE, remaining, midnight - started));
        return;
      }
    }

    reconnected = false;
    pending = true;
    let next = null;
    try {
      next = await load();
    } catch {
      // The previous image stays visible until a replacement succeeds.
    }
    pending = false;
    // Coalesce duplicate online events during the immediate retry, even if it fails.
    if (reconnectRetry) reconnected = false;
    if (stopped) return;
    const finished = now();
    if (new Date(finished).toDateString() !== today || finished < started) {
      // A request suspended overnight belongs to yesterday. Recheck once on return.
      day = undefined;
    } else {
      day = today;
      checked = finished;
      retry = next && !next.fallback ? 0 : Math.min(NORMAL, retry ? retry * 2 : MINUTE);
      show(next);
    }
    void check();
  }

  const signals = [[win, "focus"], [win, "pageshow"], [win, "online"], [doc, "visibilitychange"], [doc, "resume"]];
  for (const [target, type] of signals) target.addEventListener(type, check);
  void check();
  return () => {
    stopped = true;
    win.clearTimeout(timer);
    for (const [target, type] of signals) target.removeEventListener(type, check);
  };
}
