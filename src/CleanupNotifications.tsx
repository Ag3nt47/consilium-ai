import { useEffect, useState } from "react";
import { api } from "./api";
import { cleanupNotices, type CleanupNotice } from "./cleanup-notice.mjs";

const KEY = "consilium.cleanup.lastNotice";

export function CleanupNotifications() {
  const [queue, setQueue] = useState<CleanupNotice[]>([]);
  const notice = queue[0];

  useEffect(() => {
    const openedAt = Date.now();
    let observed: string | null = null;
    try { observed = localStorage.getItem(KEY); } catch { /* Session-only if storage is unavailable. */ }
    let disposed = false;
    let timer: number | undefined;
    async function check() {
      try {
        const status = await api.cleanupStatus();
        if (disposed) return;
        const next = cleanupNotices(status, observed, openedAt, Date.now());
        if (next.length) {
          observed = next[next.length - 1].id;
          setQueue(items => [...items, ...next]);
        }
      } catch { /* The cleaner and the app may be updating independently. */ }
      if (!disposed) timer = window.setTimeout(check, 5000);
    }
    void check();
    return () => { disposed = true; window.clearTimeout(timer); };
  }, []);

  useEffect(() => {
    if (!notice) return;
    try { localStorage.setItem(KEY, notice.id); } catch { /* Already deduplicated in memory. */ }
    if (document.hidden && "Notification" in window && Notification.permission === "granted") {
      try { new Notification(notice.title, { body: notice.detail, tag: notice.id }); } catch { /* In-app notice remains. */ }
    }
    const timer = window.setTimeout(() => setQueue(items => items.slice(1)), notice.state === "running" ? 3500 : 12000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  if (!notice) return null;
  return <div className="cleanup-notice" data-state={notice.state} role="status" aria-atomic="true">
    <div><strong>{notice.title}</strong><div>{notice.detail}</div></div>
    <button type="button" aria-label="Dismiss cleanup notification" onClick={() => setQueue(items => items.slice(1))}>×</button>
  </div>;
}
