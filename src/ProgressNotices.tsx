// The "Running now" box: one small card per running thing (a build, a timer, an AI working to a
// plan), each with a bar, a percentage and the time left, counting down by the clock between
// updates. What a notice is and where notices come from is in progress-notices.mjs.
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { CardReveal } from "./CardReveal";
import "./progress-notices.css";
import { MAX_SHOWN, formatLeft, noticeBoard, noticeView, visibleNotices, type ProgressNotice } from "./progress-notices.mjs";

/** How long a new notice plays the card arrival animation. */
const ARRIVAL_MS = 1250;
const TICK_MS = 1000;

function NoticeCard({ notice, now, onClose }: { notice: ProgressNotice; now: number; onClose: () => void }) {
  const [arriving, setArriving] = useState(true);
  useEffect(() => {
    const timer = window.setTimeout(() => setArriving(false), ARRIVAL_MS);
    return () => window.clearTimeout(timer);
  }, []);
  const view = noticeView(notice, now);
  const percent = view.percent === null ? null : Math.round(view.percent);
  const status = notice.state === "done" ? "Done"
    : notice.state === "failed" ? "Failed"
    : view.overdue ? "taking longer than expected"
    : formatLeft(view.leftMs);
  const open = notice.href ? () => void openUrl(notice.href as string).catch(() => undefined) : undefined;
  return (
    <div
      className={`progress-notice progress-notice-${notice.state}${open ? " progress-notice-link" : ""}`}
      data-reveal="module" data-reveal-active={arriving ? "true" : undefined}
      role="group" aria-label={`${notice.label}${percent === null ? "" : `, ${percent}%`}${status ? `, ${status}` : ""}`}
    >
      <CardReveal>
        <div className="progress-notice-head">
          {open
            ? <button type="button" className="progress-notice-label" onClick={open} title={`${notice.label}. Click for details.`}>{notice.label}</button>
            : <span className="progress-notice-label" title={notice.label}>{notice.label}</span>}
          {notice.source && <span className="progress-notice-source">{notice.source}</span>}
          <button type="button" className="progress-notice-close" onClick={onClose} aria-label={`Hide ${notice.label}`} title="Hide this notice">×</button>
        </div>
        <div
          className={`progress-notice-meter${percent === null ? " progress-notice-meter-unknown" : ""}`}
          role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined} aria-label={notice.label}
        >
          <span style={percent === null ? undefined : { transform: `scaleX(${percent / 100})` }} />
        </div>
        <div className="progress-notice-foot">
          {percent !== null && <b className="progress-notice-percent">{percent}%</b>}
          {status && <span className="progress-notice-left">{status}</span>}
          {notice.detail && <span className="progress-notice-detail" title={notice.detail}>{notice.detail}</span>}
        </div>
      </CardReveal>
    </div>
  );
}

/** `notices` are the ones the window works out itself; posted ones come from the notice board. */
export function ProgressNotices({ notices }: { notices: readonly ProgressNotice[] }) {
  const posted = useSyncExternalStore(noticeBoard.subscribe, noticeBoard.snapshot);
  const [now, setNow] = useState(() => Date.now());
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(() => new Set());
  const all = useMemo(() => [...notices, ...posted], [notices, posted]);

  // The clock only runs while there is something to draw. A notice that has gone stale cannot
  // come back without an update, and an update changes `all` and starts the clock again.
  useEffect(() => {
    const start = Date.now();
    setNow(start);
    if (!visibleNotices(all, start, dismissed).length) return;
    const timer = window.setInterval(() => setNow(Date.now()), TICK_MS);
    return () => window.clearInterval(timer);
  }, [all, dismissed]);

  const live = visibleNotices(all, now, dismissed);
  if (!live.length) return null;
  const shown = live.slice(-MAX_SHOWN);
  const hidden = live.length - shown.length;
  return (
    <aside className="progress-notices" aria-label="Running now">
      {hidden > 0 && <div className="progress-notices-more">+{hidden} more running</div>}
      {shown.map((notice) => (
        <NoticeCard
          key={notice.id} notice={notice} now={now}
          onClose={() => setDismissed((before) => new Set(before).add(notice.id))}
        />
      ))}
    </aside>
  );
}
